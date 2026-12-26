use crate::java::{ensure_java_runtime, required_java_major};
use crate::loaders::resolve_profile;
use crate::models::{LaunchConfig, LogEvent, MojangVersion, ProgressEvent};
use crate::settings::{
    ensure_multiplayer_unlocked, initialize_game_directory, sanitize_game_path,
};
use futures_util::StreamExt;
use md5::{Digest, Md5};
use serde_json::Value;
use sha1::Sha1;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Durdur / iptal durumu
static BUSY: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);
static GAME: Mutex<Option<Child>> = Mutex::new(None);

/// Hazırlığı iptal eder veya çalışan oyunu kapatır.
pub fn stop_launch() {
    CANCEL.store(true, Ordering::SeqCst);
    if let Ok(mut guard) = GAME.lock() {
        if let Some(child) = guard.as_mut() {
            let _ = child.kill();
        }
    }
}

async fn cancelled() {
    while !CANCEL.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Ok(true): oyun başladı. Ok(false): kullanıcı iptal etti.
pub async fn launch_minecraft(app: AppHandle, config: LaunchConfig) -> Result<bool, String> {
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("Zaten bir oyun hazırlanıyor veya çalışıyor.".to_string());
    }
    CANCEL.store(false, Ordering::SeqCst);

    // Future bırakıldığında (iptal) devam eden indirmeler de durur.
    let result = tokio::select! {
        r = prepare_and_spawn(app.clone(), config) => r.map(|_| true),
        _ = cancelled() => Ok(false),
    };

    if !matches!(result, Ok(true)) {
        BUSY.store(false, Ordering::SeqCst);
    }
    result
}

#[derive(Debug, Clone)]
pub struct DownloadTask {
    pub url: String,
    pub dest: PathBuf,
    pub label: String,
    pub sha1: Option<String>,
}

#[derive(Debug, Clone)]
struct ResolvedLib {
    path: PathBuf,
    url: Option<String>,
    /// Eski tip native jar: natives klasörüne açılır, classpath'e girmez.
    is_native: bool,
    extract_exclude: Vec<String>,
    sha1: Option<String>,
}

pub async fn fetch_mojang_manifest(client: &reqwest::Client) -> Result<Vec<MojangVersion>, String> {
    let urls = [
        "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
        "https://launchermeta.mojang.com/mc/game/version_manifest.json",
    ];
    for url in urls {
        if let Ok(resp) = client.get(url).send().await {
            if resp.status().is_success() {
                if let Ok(json) = resp.json::<Value>().await {
                    if let Some(arr) = json.get("versions").and_then(|v| v.as_array()) {
                        let mut out = Vec::with_capacity(arr.len());
                        for item in arr {
                            let id = item.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                            let vtype = item.get("type").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                            let vurl = item.get("url").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                            let rtime = item.get("releaseTime").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                            if !id.is_empty() && !vurl.is_empty() {
                                out.push(MojangVersion {
                                    id,
                                    version_type: vtype,
                                    url: vurl,
                                    release_time: rtime,
                                });
                            }
                        }
                        if !out.is_empty() {
                            return Ok(out);
                        }
                    }
                }
            }
        }
    }
    Err("Mojang sürüm manifestosu alınamadı.".to_string())
}

fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    dest.with_file_name(name)
}

async fn download_once(client: &reqwest::Client, url: &str, dest: &Path, sha1: Option<&str>) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Klasör oluşturulamadı: {}", e))?;
    }
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("İstek hatası ({}): {}", url, e))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {} ({})", resp.status(), url));
    }

    // Önce .part dosyasına yazılır; yarım kalan indirme asla asıl dosya sayılmaz.
    let tmp = part_path(dest);
    let mut file = fs::File::create(&tmp).map_err(|e| format!("Dosya oluşturulamadı: {}", e))?;
    let mut hasher = Sha1::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let data = chunk.map_err(|e| format!("Akış hatası: {}", e))?;
        hasher.update(&data);
        file.write_all(&data).map_err(|e| format!("Yazma hatası: {}", e))?;
    }
    drop(file);

    if let Some(expected) = sha1.filter(|h| !h.is_empty()) {
        let actual: String = hasher.finalize().iter().map(|b| format!("{:02x}", b)).collect();
        if !actual.eq_ignore_ascii_case(expected) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("Dosya bozuk indi (SHA1 uyuşmuyor): {}", url));
        }
    }
    fs::rename(&tmp, dest).map_err(|e| format!("Dosya taşınamadı: {}", e))
}

pub async fn download_to_file(client: &reqwest::Client, url: &str, dest: &Path, sha1: Option<&str>) -> Result<(), String> {
    let mut last = String::new();
    for attempt in 0..3u64 {
        match download_once(client, url, dest, sha1).await {
            Ok(()) => return Ok(()),
            Err(e) => last = e,
        }
        tokio::time::sleep(Duration::from_millis(500 * (attempt + 1))).await;
    }
    Err(last)
}

/// Görevleri paralel indirir, başarısız olanların listesini döndürür.
async fn download_all(
    app: &AppHandle,
    client: &reqwest::Client,
    tasks: Vec<DownloadTask>,
    parallel: usize,
    stage: &str,
    title: &str,
) -> Vec<String> {
    let total = tasks.len() as u64;
    let mut failed = Vec::new();
    let mut done = 0u64;
    let mut stream = futures_util::stream::iter(tasks.into_iter().map(|task| {
        let client = client.clone();
        async move {
            let res = download_to_file(&client, &task.url, &task.dest, task.sha1.as_deref()).await;
            (task.label, res)
        }
    }))
    .buffer_unordered(parallel);

    while let Some((label, res)) = stream.next().await {
        done += 1;
        if let Err(e) = res {
            emit_log(app, "warn", format!("İndirilemedi ({}): {}", label, e));
            failed.push(label);
        }
        if total < 200 || done % 25 == 0 || done == total {
            emit_progress(app, stage, done, total, format!("{} ({}/{})", title, done, total));
        }
    }
    failed
}

pub fn emit_progress(app: &AppHandle, stage: &str, task: u64, total: u64, message: String) {
    let _ = app.emit(
        "launcher-progress",
        ProgressEvent { stage: stage.to_string(), task, total, message },
    );
}

pub async fn ensure_version_json(
    client: &reqwest::Client,
    game_root: &Path,
    version_id: &str,
    manifest: &mut Option<Vec<MojangVersion>>,
) -> Result<Value, String> {
    let json_path = game_root
        .join("versions")
        .join(version_id)
        .join(format!("{}.json", version_id));

    if json_path.exists() {
        if let Ok(raw) = fs::read_to_string(&json_path) {
            if let Ok(parsed) = serde_json::from_str::<Value>(&raw) {
                return Ok(parsed);
            }
        }
    }

    if manifest.is_none() {
        *manifest = Some(fetch_mojang_manifest(client).await?);
    }
    let list = manifest.as_ref().unwrap();
    let entry = list
        .iter()
        .find(|v| v.id == version_id || v.id.eq_ignore_ascii_case(version_id))
        .ok_or_else(|| format!("Sürüm Mojang manifestosunda bulunamadı: {}", version_id))?;

    let resp = client
        .get(&entry.url)
        .send()
        .await
        .map_err(|e| format!("Sürüm JSON indirilemedi: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("Sürüm JSON HTTP {}", resp.status()));
    }
    let text = resp.text().await.map_err(|e| e.to_string())?;
    let parsed: Value = serde_json::from_str(&text)
        .map_err(|e| format!("Sürüm JSON ayrıştırılamadı: {}", e))?;

    if let Some(parent) = json_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(&json_path, &text);
    Ok(parsed)
}

fn rules_allow(rules: Option<&Vec<Value>>, has_custom_resolution: bool) -> bool {
    let Some(rules_arr) = rules else {
        return true;
    };
    if rules_arr.is_empty() {
        return true;
    }

    let mut allowed = false;
    for rule in rules_arr {
        let action = rule.get("action").and_then(|v| v.as_str()).unwrap_or("allow");
        let mut matches = true;

        if let Some(os_obj) = rule.get("os").and_then(|v| v.as_object()) {
            if let Some(name) = os_obj.get("name").and_then(|v| v.as_str()) {
                if name != "windows" {
                    matches = false;
                }
            }
            if let Some(arch) = os_obj.get("arch").and_then(|v| v.as_str()) {
                if arch == "x86" {
                    matches = false;
                }
            }
        }

        if let Some(features) = rule.get("features").and_then(|v| v.as_object()) {
            for (k, v) in features {
                let expected = v.as_bool().unwrap_or(false);
                let actual = match k.as_str() {
                    "has_custom_resolution" => has_custom_resolution,
                    "is_demo_user" => false,
                    _ => false,
                };
                if actual != expected {
                    matches = false;
                }
            }
        }

        if matches {
            allowed = action == "allow";
        }
    }
    allowed
}

fn maven_coords_to_rel_and_url(coords: &str, base_url: Option<&str>) -> Option<(PathBuf, String)> {
    // Format: group:artifact:version[:classifier][@ext]
    let (coords_clean, ext) = if let Some((c, e)) = coords.split_once('@') {
        (c, e)
    } else {
        (coords, "jar")
    };
    let parts: Vec<&str> = coords_clean.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let group_slash = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    let classifier = parts.get(3).map(|c| format!("-{}", c)).unwrap_or_default();
    let filename = format!("{}-{}{}.{}", artifact, version, classifier, ext);

    let mut rel = PathBuf::new();
    for seg in group_slash.split('/') {
        rel.push(seg);
    }
    rel.push(artifact);
    rel.push(version);
    rel.push(&filename);

    let repo = base_url.unwrap_or("https://libraries.minecraft.net/");
    let repo_trimmed = repo.trim_end_matches('/');
    let url = format!("{}/{}/{}/{}/{}", repo_trimmed, group_slash, artifact, version, filename);
    Some((rel, url))
}

fn lib_dedup_key(lib: &Value) -> Option<String> {
    let name = lib.get("name").and_then(|v| v.as_str())?;
    let parts: Vec<&str> = name.split(':').collect();
    if parts.len() >= 4 {
        Some(format!("{}:{}:{}", parts[0], parts[1], parts[3]))
    } else if parts.len() >= 2 {
        Some(format!("{}:{}", parts[0], parts[1]))
    } else {
        Some(name.to_string())
    }
}

/// "group:artifact:version:natives-windows[-arm64|-x86]" adlarından yalnızca
/// bu bilgisayarın mimarisine ait olanı kabul eder.
fn native_classifier_matches(name: &str) -> bool {
    match name.split(':').nth(3) {
        Some(c) if c.starts_with("natives-windows") => {
            let wanted = if cfg!(target_arch = "aarch64") {
                "natives-windows-arm64"
            } else {
                "natives-windows"
            };
            c == wanted
        }
        _ => true,
    }
}

fn artifact_parts(node: &Value) -> Option<(&str, Option<String>, Option<String>)> {
    let path = node.get("path").and_then(|p| p.as_str())?;
    let text = |key: &str| {
        node.get(key)
            .and_then(|u| u.as_str())
            .filter(|u| !u.is_empty())
            .map(|u| u.to_string())
    };
    Some((path, text("url"), text("sha1")))
}

fn join_rel(base: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(base.to_path_buf(), |p, seg| p.join(seg))
}

fn resolve_library(lib: &Value, libraries_dir: &Path) -> Vec<ResolvedLib> {
    let mut out = Vec::new();
    let rules = lib.get("rules").and_then(|v| v.as_array());
    let name = lib.get("name").and_then(|n| n.as_str()).unwrap_or_default();
    if !rules_allow(rules, true) || !native_classifier_matches(name) {
        return out;
    }

    let extract_exclude: Vec<String> = lib
        .get("extract")
        .and_then(|e| e.get("exclude"))
        .and_then(|a| a.as_array())
        .map(|arr| arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();

    let downloads = lib.get("downloads");

    // 1. Normal jar. 1.19+ native jar'ları da buradadır ve classpath'e girer;
    //    LWJGL içindeki dll'leri kendisi çıkarır.
    if let Some(artifact) = downloads.and_then(|d| d.get("artifact")) {
        if let Some((path, url, sha1)) = artifact_parts(artifact) {
            out.push(ResolvedLib {
                path: join_rel(libraries_dir, path),
                url,
                is_native: false,
                extract_exclude: Vec::new(),
                sha1,
            });
        }
    } else if downloads.is_none() && !name.is_empty() {
        // Yalnızca Maven koordinatı (Fabric, eski Forge)
        let base_url = lib.get("url").and_then(|u| u.as_str());
        let repo = base_url.or_else(|| {
            if name.starts_with("net.fabricmc") || name.starts_with("org.ow2.asm") {
                Some("https://maven.fabricmc.net/")
            } else if name.starts_with("net.minecraftforge") || name.starts_with("cpw.mods") {
                Some("https://maven.minecraftforge.net/")
            } else if name.starts_with("net.neoforged") {
                Some("https://maven.neoforged.net/releases/")
            } else {
                Some("https://libraries.minecraft.net/")
            }
        });
        if let Some((rel, url)) = maven_coords_to_rel_and_url(name, repo) {
            out.push(ResolvedLib {
                path: libraries_dir.join(rel),
                url: Some(url),
                is_native: false,
                extract_exclude: Vec::new(),
                sha1: lib.get("sha1").and_then(|v| v.as_str()).map(|s| s.to_string()),
            });
        }
    }

    // 2. Eski tip native'ler (1.18.2 ve öncesi)
    if let Some(win_key_raw) = lib.get("natives").and_then(|n| n.get("windows")).and_then(|w| w.as_str()) {
        let win_key = win_key_raw.replace("${arch}", "64");
        let classifier = downloads
            .and_then(|d| d.get("classifiers"))
            .and_then(|c| c.get(&win_key));
        if let Some((path, url, sha1)) = classifier.and_then(artifact_parts) {
            out.push(ResolvedLib {
                path: join_rel(libraries_dir, path),
                url,
                is_native: true,
                extract_exclude,
                sha1,
            });
        }
    }

    out
}

/// Zincirdeki (alt profil -> vanilla) kütüphaneleri birleştirir. Aynı kütüphaneyi
/// yalnızca *üst* seviyede eler; aynı JSON içindeki ikinci kayıt (native'ler) korunur.
fn merge_libraries(chain: &[Value], libraries_dir: &Path) -> Vec<ResolvedLib> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for j in chain {
        let mut level = Vec::new();
        if let Some(libs) = j.get("libraries").and_then(|l| l.as_array()) {
            for lib in libs {
                if !rules_allow(lib.get("rules").and_then(|r| r.as_array()), true) {
                    continue;
                }
                if let Some(key) = lib_dedup_key(lib) {
                    if seen.contains(&key) {
                        continue;
                    }
                    level.push(key);
                }
                out.extend(resolve_library(lib, libraries_dir));
            }
        }
        seen.extend(level);
    }
    out
}

fn extract_native_jar(jar_path: &Path, natives_dir: &Path, excludes: &[String]) {
    let Ok(file) = fs::File::open(jar_path) else {
        return;
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return;
    };
    let _ = fs::create_dir_all(natives_dir);

    for i in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let Some(rel_path) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let rel_str = rel_path.to_string_lossy().replace('\\', "/");
        if rel_str.starts_with("META-INF/") {
            continue;
        }
        if excludes.iter().any(|ex| rel_str.starts_with(ex.as_str())) {
            continue;
        }
        // Extract .dll or any native file
        let out_path = natives_dir.join(&rel_path);
        if let Some(parent) = out_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut out_file) = fs::File::create(&out_path) {
            let _ = std::io::copy(&mut entry, &mut out_file);
        }
    }
}

fn collect_arguments(arr: Option<&Vec<Value>>, has_custom_resolution: bool) -> Vec<String> {
    let mut out = Vec::new();
    let Some(items) = arr else {
        return out;
    };
    for item in items {
        if let Some(s) = item.as_str() {
            out.push(s.to_string());
        } else if let Some(obj) = item.as_object() {
            let rules = obj.get("rules").and_then(|r| r.as_array());
            if !rules_allow(rules, has_custom_resolution) {
                continue;
            }
            if let Some(val) = obj.get("value") {
                if let Some(s) = val.as_str() {
                    out.push(s.to_string());
                } else if let Some(vals) = val.as_array() {
                    for v in vals {
                        if let Some(s) = v.as_str() {
                            out.push(s.to_string());
                        }
                    }
                }
            }
        }
    }
    out
}

fn substitute_vars(input: &str, vars: &HashMap<&str, String>) -> String {
    let mut res = input.to_string();
    for (k, v) in vars {
        res = res.replace(k, v);
    }
    res
}

fn offline_uuid(username: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(format!("OfflinePlayer:{}", username).as_bytes());
    let result = hasher.finalize();
    result.iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn emit_log(app: &AppHandle, log_type: &str, text: impl Into<String>) {
    let _ = app.emit(
        "launcher-log",
        LogEvent {
            log_type: log_type.to_string(),
            text: text.into(),
        },
    );
}

async fn prepare_and_spawn(app: AppHandle, config: LaunchConfig) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .user_agent("LxClient/2.0")
        .build()
        .map_err(|e| e.to_string())?;

    let game_root = sanitize_game_path(config.game_directory.as_deref());
    initialize_game_directory(&game_root)?;

    let player_name = if config.username.trim().is_empty() {
        "Oyuncu".to_string()
    } else {
        config.username.trim().to_string()
    };
    let player_uuid = offline_uuid(&player_name);
    let requested = config.version.trim().to_string();
    let loader = config.loader.clone().unwrap_or_else(|| "vanilla".to_string());

    emit_log(
        &app,
        "system",
        format!(
            "Başlatma hazırlanıyor: {} | Sürüm: {} ({}) | RAM: {} MB",
            player_name, requested, loader, config.memory_max
        ),
    );
    emit_log(
        &app,
        "system",
        format!("Oyun Dizini: {}", game_root.display()),
    );

    let mut manifest_cache: Option<Vec<MojangVersion>> = None;

    // 0. Seçilen loader kurulu değilse kur
    let version_id = resolve_profile(&app, &client, &game_root, &requested, &loader, &mut manifest_cache).await?;

    // Klasik launcher düzeni: mods, dünyalar ve ayarlar doğrudan .minecraft içinde
    let play_dir = game_root.clone();
    initialize_game_directory(&play_dir)?;
    ensure_multiplayer_unlocked(&play_dir);

    // 1. Resolve inheritsFrom chain (child -> root)
    let mut chain: Vec<Value> = Vec::new();
    let mut visited: HashSet<String> = HashSet::new();
    let mut current_id = version_id.clone();

    for _ in 0..6 {
        if !visited.insert(current_id.clone()) {
            return Err(format!("Döngüsel inheritsFrom algılandı: {}", current_id));
        }
        let json = ensure_version_json(&client, &game_root, &current_id, &mut manifest_cache).await?;
        let next_parent = json
            .get("inheritsFrom")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty() && *s != current_id)
            .map(|s| s.to_string());
        chain.push(json);
        match next_parent {
            Some(parent_id) => current_id = parent_id,
            None => break,
        }
    }

    // chain[0] = child (e.g. Forge/Fabric), chain.last() = root vanilla (e.g. 1.20.1)
    let child_json = chain.first().unwrap();
    let root_json = chain.last().unwrap();
    let base_version_id = root_json
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or(&current_id)
        .to_string();

    let main_class = chain
        .iter()
        .find_map(|j| j.get("mainClass").and_then(|v| v.as_str()))
        .ok_or_else(|| "Sürüm JSON içinde mainClass bulunamadı!".to_string())?
        .to_string();

    emit_log(
        &app,
        "system",
        format!(
            "Profil çözümlendi: {} (Temel: {}, MainClass: {})",
            version_id, base_version_id, main_class
        ),
    );

    // 2. Determine and prepare Java
    let json_java_major = chain
        .iter()
        .find_map(|j| {
            j.get("javaVersion")
                .and_then(|jv| jv.get("majorVersion"))
                .and_then(|m| m.as_u64())
        })
        .map(|m| m as u32);
    let target_java_major = required_java_major(&base_version_id, json_java_major);
    let java_info = ensure_java_runtime(
        &app,
        &client,
        config.java_path.as_deref(),
        target_java_major,
    )
    .await?;

    // Windows High Performance GPU preference
    #[cfg(windows)]
    {
        use winreg::enums::*;
        use winreg::RegKey;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok((key, _)) = hkcu.create_subkey(r"SOFTWARE\Microsoft\DirectX\UserGpuPreferences") {
            if key.set_value(&java_info.path, &"GpuPreference=2;").is_ok() {
                emit_log(&app, "system", "[Sistem] Harici GPU yüksek performans tercihi ayarlandı.");
            }
        }
    }

    // 3. Ensure base client JAR exists
    let base_jar_path = game_root
        .join("versions")
        .join(&base_version_id)
        .join(format!("{}.jar", base_version_id));
    let client_info = root_json.get("downloads").and_then(|d| d.get("client"));
    let client_size = client_info.and_then(|c| c.get("size")).and_then(|v| v.as_u64());
    let jar_ok = fs::metadata(&base_jar_path)
        .map(|m| m.len() > 0 && client_size.map_or(true, |s| s == m.len()))
        .unwrap_or(false);
    if !jar_ok {
        let client_url = client_info
            .and_then(|c| c.get("url"))
            .and_then(|u| u.as_str())
            .ok_or_else(|| format!("{} için client.jar indirme adresi bulunamadı.", base_version_id))?;
        emit_log(&app, "system", format!("Temel istemci ({}.jar) indiriliyor...", base_version_id));
        emit_progress(&app, "classes", 0, 1, format!("{}.jar indiriliyor...", base_version_id));
        let sha1 = client_info.and_then(|c| c.get("sha1")).and_then(|v| v.as_str());
        download_to_file(&client, client_url, &base_jar_path, sha1).await?;
    }

    // Resmi launcher gibi: client jar profilin kendi adıyla classpath'e girer.
    // (Forge'un ignoreList'i ${version_name}.jar adını bekler.)
    let version_jar = game_root
        .join("versions")
        .join(&version_id)
        .join(format!("{}.jar", version_id));
    if version_jar != base_jar_path
        && fs::metadata(&version_jar).map(|m| m.len() == 0).unwrap_or(true)
    {
        if let Some(parent) = version_jar.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::copy(&base_jar_path, &version_jar).map_err(|e| format!("Profil jar'ı hazırlanamadı: {}", e))?;
    }

    // 4. Libraries
    let libraries_dir = game_root.join("libraries");
    let natives_dir = game_root.join("natives").join(&version_id);
    for sub in ["java", "jna", "lwjgl", "netty"] {
        let _ = fs::create_dir_all(natives_dir.join(sub));
    }

    let resolved_libs = merge_libraries(&chain, &libraries_dir);

    let mut missing: Vec<DownloadTask> = Vec::new();
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();
    for lib in &resolved_libs {
        if fs::metadata(&lib.path).map(|m| m.len() > 0).unwrap_or(false) {
            continue;
        }
        if let (Some(url), true) = (&lib.url, seen_paths.insert(lib.path.clone())) {
            missing.push(DownloadTask {
                url: url.clone(),
                dest: lib.path.clone(),
                label: lib.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                sha1: lib.sha1.clone(),
            });
        }
    }
    if !missing.is_empty() {
        emit_log(&app, "system", format!("{} adet eksik kütüphane indiriliyor...", missing.len()));
        let failed = download_all(&app, &client, missing, 10, "classes", "Kütüphaneler").await;
        if !failed.is_empty() {
            return Err(format!(
                "{} kütüphane indirilemedi ({}). İnternet bağlantını kontrol edip tekrar dene.",
                failed.len(),
                failed.join(", ")
            ));
        }
    }

    let mut classpath_entries: Vec<String> = Vec::new();
    let mut cp_seen: HashSet<PathBuf> = HashSet::new();
    for lib in &resolved_libs {
        if !lib.path.exists() {
            return Err(format!(
                "Kütüphane eksik: {}. versions/{} klasörünü silip profili yeniden kur.",
                lib.path.display(),
                version_id
            ));
        }
        if lib.is_native {
            extract_native_jar(&lib.path, &natives_dir, &lib.extract_exclude);
        } else if cp_seen.insert(lib.path.clone()) {
            classpath_entries.push(lib.path.to_string_lossy().to_string());
        }
    }
    classpath_entries.push(version_jar.to_string_lossy().to_string());

    // 5. Asset Index & Assets Download
    let assets_dir = game_root.join("assets");
    let indexes_dir = assets_dir.join("indexes");
    let objects_dir = assets_dir.join("objects");
    let _ = fs::create_dir_all(&indexes_dir);
    let _ = fs::create_dir_all(&objects_dir);

    let asset_index_obj = chain
        .iter()
        .rev()
        .find_map(|j| j.get("assetIndex"))
        .or_else(|| child_json.get("assetIndex"));

    let asset_index_id = asset_index_obj
        .and_then(|a| a.get("id"))
        .and_then(|v| v.as_str())
        .or_else(|| root_json.get("assets").and_then(|v| v.as_str()))
        .unwrap_or(&base_version_id)
        .to_string();

    let asset_index_file = indexes_dir.join(format!("{}.json", asset_index_id));
    if !asset_index_file.exists() {
        if let Some(url) = asset_index_obj.and_then(|a| a.get("url")).and_then(|u| u.as_str()) {
            emit_log(&app, "system", format!("Varlık indeksi ({}.json) indiriliyor...", asset_index_id));
            download_to_file(&client, url, &asset_index_file, None).await?;
        }
    }

    let mut game_assets_dir = assets_dir.clone();
    let idx_raw = fs::read_to_string(&asset_index_file)
        .map_err(|e| format!("Varlık indeksi okunamadı: {}", e))?;
    let idx_json: Value = serde_json::from_str(&idx_raw).map_err(|e| {
        let _ = fs::remove_file(&asset_index_file);
        format!("Varlık indeksi bozuk, tekrar dene: {}", e)
    })?;
    if let Some(objects) = idx_json.get("objects").and_then(|o| o.as_object()) {
        let mut missing_assets: Vec<DownloadTask> = Vec::new();
        let mut queued: HashSet<String> = HashSet::new();
        for obj in objects.values() {
            let Some(hash) = obj.get("hash").and_then(|h| h.as_str()).filter(|h| h.len() >= 8) else {
                continue;
            };
            let prefix = &hash[..2];
            let dest = objects_dir.join(prefix).join(hash);
            let size = obj.get("size").and_then(|v| v.as_u64());
            let ok = fs::metadata(&dest).map(|m| size.map_or(true, |s| s == m.len())).unwrap_or(false);
            if !ok && queued.insert(hash.to_string()) {
                missing_assets.push(DownloadTask {
                    url: format!("https://resources.download.minecraft.net/{}/{}", prefix, hash),
                    dest,
                    label: hash[..8].to_string(),
                    sha1: Some(hash.to_string()),
                });
            }
        }
        if !missing_assets.is_empty() {
            emit_log(&app, "system", format!("{} adet eksik oyun varlığı (ses/doku) indiriliyor...", missing_assets.len()));
            let failed = download_all(&app, &client, missing_assets, 16, "assets", "Ses ve dokular").await;
            if !failed.is_empty() {
                emit_log(&app, "warn", format!("{} varlık indirilemedi; bazı sesler eksik olabilir.", failed.len()));
            }
        }

        // 1.7.2 ve öncesi dosyaları hash ile değil gerçek adıyla arar
        let flag = |k: &str| idx_json.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
        let legacy_dir = if flag("map_to_resources") {
            Some(play_dir.join("resources"))
        } else if flag("virtual") {
            Some(assets_dir.join("virtual").join(&asset_index_id))
        } else {
            None
        };
        if let Some(dir) = legacy_dir {
            for (name, obj) in objects {
                let Some(hash) = obj.get("hash").and_then(|h| h.as_str()).filter(|h| h.len() >= 2) else {
                    continue;
                };
                let rel = Path::new(name);
                if rel.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
                    continue;
                }
                let target = dir.join(rel);
                if !target.exists() {
                    if let Some(parent) = target.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    let _ = fs::copy(objects_dir.join(&hash[..2]).join(hash), &target);
                }
            }
            game_assets_dir = dir;
        }
    }

    // Mojang'ın log4j ayarı (eski sürümlerde Log4Shell açığını da kapatır)
    let mut log_arg: Option<String> = None;
    if let Some(logging) = chain.iter().find_map(|j| j.get("logging").and_then(|l| l.get("client"))) {
        let file = logging.get("file");
        let field = |k: &str| file.and_then(|f| f.get(k)).and_then(|v| v.as_str());
        if let (Some(id), Some(url), Some(argument)) =
            (field("id"), field("url"), logging.get("argument").and_then(|v| v.as_str()))
        {
            let path = assets_dir.join("log_configs").join(id);
            if !path.exists() {
                download_to_file(&client, url, &path, field("sha1")).await?;
            }
            log_arg = Some(argument.replace("${path}", &path.to_string_lossy()));
        }
    }

    // 6. Build JVM & Game Arguments (root -> child order!)
    let has_custom_res = true;
    let res_w = config.resolution_width.unwrap_or(1280).to_string();
    let res_h = config.resolution_height.unwrap_or(720).to_string();
    let joined_cp = classpath_entries.join(";");

    let mut vars: HashMap<&str, String> = HashMap::new();
    vars.insert("${auth_player_name}", player_name.clone());
    vars.insert("${version_name}", version_id.clone());
    vars.insert("${game_directory}", play_dir.to_string_lossy().to_string());
    vars.insert("${assets_root}", assets_dir.to_string_lossy().to_string());
    vars.insert("${game_assets}", game_assets_dir.to_string_lossy().to_string());
    vars.insert("${auth_session}", "null".to_string());
    vars.insert("${clientid}", "0".to_string());
    vars.insert("${auth_xuid}", "0".to_string());
    vars.insert("${assets_index_name}", asset_index_id.clone());
    vars.insert("${auth_uuid}", player_uuid.clone());
    vars.insert("${auth_access_token}", "null".to_string());
    vars.insert("${user_type}", "mojang".to_string());
    vars.insert("${version_type}", "release".to_string());
    vars.insert("${user_properties}", "{}".to_string());
    vars.insert("${natives_directory}", natives_dir.to_string_lossy().to_string());
    vars.insert("${launcher_name}", "LxClient".to_string());
    vars.insert("${launcher_version}", "2.0.0".to_string());
    vars.insert("${library_directory}", libraries_dir.to_string_lossy().to_string());
    vars.insert("${classpath_separator}", ";".to_string());
    vars.insert("${classpath}", joined_cp.clone());
    vars.insert("${resolution_width}", res_w.clone());
    vars.insert("${resolution_height}", res_h.clone());

    let mut raw_jvm_args: Vec<String> = Vec::new();
    let mut raw_game_args: Vec<String> = Vec::new();

    for j in chain.iter().rev() {
        if let Some(args_obj) = j.get("arguments") {
            let jvm = collect_arguments(args_obj.get("jvm").and_then(|v| v.as_array()), has_custom_res);
            raw_jvm_args.extend(jvm);
            let game = collect_arguments(args_obj.get("game").and_then(|v| v.as_array()), has_custom_res);
            raw_game_args.extend(game);
        }
    }

    // Legacy minecraftArguments fallback (1.12.2 and earlier)
    if raw_game_args.is_empty() {
        for j in &chain {
            if let Some(mc_args) = j.get("minecraftArguments").and_then(|v| v.as_str()) {
                raw_game_args = mc_args.split_whitespace().map(|s| s.to_string()).collect();
                break;
            }
        }
    }

    let mut final_args: Vec<String> = Vec::new();
    let mem_max = config.memory_max.max(512);
    let mem_min = (mem_max / 2).max(512);
    final_args.push(format!("-Xms{}M", mem_min));
    final_args.push(format!("-Xmx{}M", mem_max));

    // Offline auth overrides
    final_args.push("-Dminecraft.api.env=custom".to_string());
    final_args.push("-Dminecraft.api.auth.host=https://localhost".to_string());
    final_args.push("-Dminecraft.api.account.host=https://localhost".to_string());
    final_args.push("-Dminecraft.api.session.host=https://localhost".to_string());
    final_args.push("-Dminecraft.api.services.host=https://localhost".to_string());

    if config.aikar_flags.unwrap_or(false) {
        for flag in [
            "-XX:+UseG1GC",
            "-XX:+ParallelRefProcEnabled",
            "-XX:MaxGCPauseMillis=200",
            "-XX:+UnlockExperimentalVMOptions",
            "-XX:+DisableExplicitGC",
            "-XX:+AlwaysPreTouch",
            "-XX:G1NewSizePercent=30",
            "-XX:G1MaxNewSizePercent=40",
            "-XX:G1ReservePercent=20",
            "-XX:G1HeapWastePercent=5",
            "-XX:G1MixedGCCountTarget=4",
            "-XX:InitiatingHeapOccupancyPercent=15",
            "-XX:G1MixedGCLiveThresholdPercent=90",
            "-XX:G1RSetUpdatingPauseTimePercent=5",
            "-XX:SurvivorRatio=32",
            "-XX:+PerfDisableSharedMem",
        ] {
            final_args.push(flag.to_string());
        }
        emit_log(&app, "system", "Aikar's JVM performans bayrakları aktif.");
    }

    let mut has_cp = false;
    let mut has_lib_path = false;
    for arg in raw_jvm_args {
        let sub = substitute_vars(&arg, &vars);
        if sub == "-cp" || sub == "-classpath" {
            has_cp = true;
        }
        if sub.starts_with("-Djava.library.path=") {
            has_lib_path = true;
        }
        final_args.push(sub);
    }

    if !has_lib_path {
        final_args.push(format!("-Djava.library.path={}", natives_dir.display()));
    }
    if !has_cp {
        final_args.push("-cp".to_string());
        final_args.push(joined_cp);
    }

    if let Some(arg) = log_arg {
        final_args.push(arg);
    }

    // Main Class
    final_args.push(main_class);

    // Game Args (filter --demo and ${quickPlay...})
    let mut clean_game_args: Vec<String> = Vec::new();
    let mut skip_next = false;
    for arg in raw_game_args {
        if skip_next {
            skip_next = false;
            continue;
        }
        let trimmed = arg.trim();
        if trimmed == "--demo" {
            continue;
        }
        if trimmed == "--quickPlayPath"
            || trimmed == "--quickPlaySingleplayer"
            || trimmed == "--quickPlayMultiplayer"
            || trimmed == "--quickPlayRealms"
        {
            skip_next = true;
            continue;
        }
        if trimmed.contains("${quickPlay") {
            continue;
        }
        clean_game_args.push(substitute_vars(&arg, &vars));
    }

    if config.fullscreen.unwrap_or(false) && !clean_game_args.iter().any(|a| a == "--fullscreen") {
        clean_game_args.push("--fullscreen".to_string());
    }
    if !clean_game_args.iter().any(|a| a == "--width") {
        clean_game_args.push("--width".to_string());
        clean_game_args.push(res_w);
        clean_game_args.push("--height".to_string());
        clean_game_args.push(res_h);
    }

    final_args.extend(clean_game_args);

    emit_log(
        &app,
        "system",
        format!("Minecraft başlatılıyor (Java {})...", java_info.major),
    );
    emit_progress(&app, "launch", 1, 1, "Minecraft açılıyor...".to_string());

    let mut cmd = Command::new(&java_info.path);
    cmd.current_dir(&play_dir)
        .args(&final_args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    if CANCEL.load(Ordering::SeqCst) {
        return Err("İptal edildi".to_string());
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Java süreci başlatılamadı ({}): {}", java_info.path, e))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    *GAME.lock().map_err(|e| e.to_string())? = Some(child);
    let _ = app.emit("launcher-started", ());

    if let Some(out) = stdout {
        pipe_output(app.clone(), out, "data");
    }
    if let Some(err) = stderr {
        pipe_output(app.clone(), err, "error");
    }

    let app_wait = app.clone();
    std::thread::spawn(move || {
        let code = loop {
            {
                let Ok(mut guard) = GAME.lock() else { break -1 };
                match guard.as_mut().map(|c| c.try_wait()) {
                    Some(Ok(Some(status))) => break status.code().unwrap_or(-1),
                    Some(Ok(None)) => {}
                    _ => break -1,
                }
            }
            std::thread::sleep(Duration::from_millis(250));
        };
        if let Ok(mut guard) = GAME.lock() {
            *guard = None;
        }
        BUSY.store(false, Ordering::SeqCst);
        // Kullanıcı Durdur'a bastıysa bu bir çökme değildir
        let code = if CANCEL.load(Ordering::SeqCst) { 0 } else { code };
        let _ = app_wait.emit("launcher-close", code);
    });

    Ok(())
}

/// log4j XML olaylarını okunabilir satırlara çevirir.
fn parse_log_event(xml: &str) -> (String, &'static str) {
    let attr = |name: &str| {
        let key = format!("{}=\"", name);
        xml.split_once(&key)
            .and_then(|(_, r)| r.split_once('"'))
            .map(|(v, _)| v.to_string())
            .unwrap_or_default()
    };
    let level = attr("level");
    let mut text = format!("[{}/{}]: ", attr("thread"), level);
    let mut rest = xml;
    let mut first = true;
    while let Some((_, after)) = rest.split_once("<![CDATA[") {
        let Some((body, tail)) = after.split_once("]]>") else { break };
        if !first {
            text.push('\n');
        }
        text.push_str(body.trim_end());
        first = false;
        rest = tail;
    }
    let kind = match level.as_str() {
        "ERROR" | "FATAL" => "error",
        "WARN" => "warn",
        _ => "data",
    };
    (text, kind)
}

fn pipe_output<R: std::io::Read + Send + 'static>(app: AppHandle, source: R, kind: &'static str) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(source);
        let mut raw = Vec::new();
        let mut event = String::new();
        loop {
            raw.clear();
            // Windows'ta Java UTF-8 olmayan baytlar yazabilir; akış kesilmesin
            match reader.read_until(b'\n', &mut raw) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let line = String::from_utf8_lossy(&raw).trim_end().to_string();
            if !event.is_empty() || line.trim_start().starts_with("<log4j:Event") {
                event.push_str(&line);
                event.push('\n');
                if line.contains("</log4j:Event>") {
                    let (text, level) = parse_log_event(&event);
                    emit_log(&app, level, text);
                    event.clear();
                }
                continue;
            }
            emit_log(&app, kind, line);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modern_natives_go_on_classpath_for_this_arch_only() {
        let lib = |n: &str| {
            serde_json::json!({"name": n, "downloads": {"artifact": {"path": "a/b.jar", "url": "u"}}})
        };
        let x64 = resolve_library(&lib("org.lwjgl:lwjgl:3.4.3:natives-windows"), Path::new("l"));
        assert_eq!(x64.len(), 1);
        assert!(!x64[0].is_native);
        assert!(resolve_library(&lib("org.lwjgl:lwjgl:3.4.3:natives-windows-arm64"), Path::new("l")).is_empty());
    }

    #[test]
    fn same_level_natives_entry_survives_dedup() {
        let vanilla = serde_json::json!({"libraries": [
            {"name": "o:l:1", "downloads": {"artifact": {"path": "l1.jar", "url": "u"}}},
            {"name": "o:l:1", "natives": {"windows": "natives-windows"},
             "downloads": {"classifiers": {"natives-windows": {"path": "n.jar", "url": "u"}}}}
        ]});
        let child = serde_json::json!({"libraries": [{"name": "x:y:1", "url": "https://r/"}]});
        let out = merge_libraries(&[child, vanilla], Path::new("l"));
        assert_eq!(out.len(), 3);
        assert_eq!(out.iter().filter(|l| l.is_native).count(), 1);
    }

    #[test]
    fn xml_log_event_is_readable() {
        let xml = r#"<log4j:Event logger="a" timestamp="1" level="WARN" thread="main">
<log4j:Message><![CDATA[Merhaba]]></log4j:Message>
</log4j:Event>"#;
        assert_eq!(parse_log_event(xml), ("[main/WARN]: Merhaba".to_string(), "warn"));
    }

    /// Gerçek sürüm dosyasıyla: REAL_JSON=.../26.4.json cargo test
    #[test]
    fn real_version_json() {
        let Ok(path) = std::env::var("REAL_JSON") else { return };
        let json: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        let libs = merge_libraries(std::slice::from_ref(&json), Path::new("l"));
        let names: Vec<String> = libs.iter().map(|l| l.path.file_name().unwrap().to_string_lossy().into()).collect();
        let natives: Vec<&String> = names.iter().filter(|n| n.contains("natives")).collect();
        println!("{} kutuphane, native: {:?}", names.len(), natives);
        assert!(names.iter().any(|n| n.starts_with("lwjgl-3") && n.ends_with("natives-windows.jar")));
        assert!(!names.iter().any(|n| n.contains("arm64") || n.contains("linux") || n.contains("macos")));
    }
}
