//! Fabric ve Forge'u tek tıkla kurar.

use crate::java::{ensure_java_runtime, required_java_major};
use crate::launcher::{download_to_file, emit_log, emit_progress, ensure_version_json};
use crate::models::MojangVersion;
use crate::settings::{get_user_data_dir, is_loader, scan_installed_versions};
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::Stdio;
use tauri::AppHandle;
use tokio::io::{AsyncBufReadExt, BufReader};

/// "forge-47.3.10" > "forge-47.3.9" olacak şekilde sayıları sayı olarak karşılaştırır.
fn version_key(id: &str) -> Vec<u64> {
    id.split(|c: char| !c.is_ascii_digit())
        .filter_map(|p| p.parse().ok())
        .collect()
}

fn find_installed(root: &Path, mc: &str, loader: &str) -> Option<String> {
    scan_installed_versions(root)
        .into_iter()
        .filter(|v| v.kind == loader && v.inherits_from.as_deref() == Some(mc))
        .map(|v| v.id)
        .max_by_key(|id| version_key(id))
}

pub async fn resolve_profile(
    app: &AppHandle,
    client: &reqwest::Client,
    root: &Path,
    requested: &str,
    loader: &str,
    manifest: &mut Option<Vec<MojangVersion>>,
) -> Result<String, String> {
    // Doğrudan kurulu bir modlu profil istenmiş olabilir
    if let Some(v) = scan_installed_versions(root).into_iter().find(|v| v.id == requested) {
        if is_loader(&v.kind) {
            return Ok(v.id);
        }
    }
    if !is_loader(loader) {
        return Ok(requested.to_string());
    }

    // Yarım kalan Forge kurulumu "kurulu" sayılmasın
    let pending = get_user_data_dir()
        .join("installers")
        .join(format!("{}-{}.pending", loader, requested));
    if !pending.exists() {
        if let Some(id) = find_installed(root, requested, loader) {
            return Ok(id);
        }
    }

    match loader {
        "fabric" => install_fabric(app, client, root, requested).await,
        "forge" => {
            if let Some(parent) = pending.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::write(&pending, "").map_err(|e| e.to_string())?;
            let id = install_forge(app, client, root, requested, manifest).await?;
            let _ = fs::remove_file(&pending);
            Ok(id)
        }
        other => Err(format!("{} otomatik kurulumu henüz yok; kendi installer'ı ile kurman gerekiyor.", other)),
    }
}

async fn get_json(client: &reqwest::Client, url: &str) -> Result<Value, String> {
    let resp = client.get(url).send().await.map_err(|e| format!("Bağlantı hatası: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {} ({})", resp.status(), url));
    }
    resp.json::<Value>().await.map_err(|e| e.to_string())
}

async fn install_fabric(app: &AppHandle, client: &reqwest::Client, root: &Path, mc: &str) -> Result<String, String> {
    emit_progress(app, "loader", 0, 1, format!("Fabric {} kuruluyor...", mc));
    let base = format!("https://meta.fabricmc.net/v2/versions/loader/{}", mc);
    let list = get_json(client, &base)
        .await
        .map_err(|e| format!("Fabric {} sürümünü desteklemiyor olabilir: {}", mc, e))?;
    let entries = list.as_array().cloned().unwrap_or_default();
    let loader = entries
        .iter()
        .find(|e| e["loader"]["stable"].as_bool() == Some(true))
        .or_else(|| entries.first())
        .and_then(|e| e["loader"]["version"].as_str())
        .ok_or_else(|| format!("Fabric, {} sürümünü desteklemiyor.", mc))?;

    let json = get_json(client, &format!("{}/{}/profile/json", base, loader)).await?;
    let id = json["id"].as_str().ok_or("Fabric profili geçersiz")?.to_string();
    let dir = root.join("versions").join(&id);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(dir.join(format!("{}.json", id)), json.to_string()).map_err(|e| e.to_string())?;
    emit_log(app, "system", format!("Fabric Loader {} kuruldu.", loader));
    Ok(id)
}

async fn install_forge(
    app: &AppHandle,
    client: &reqwest::Client,
    root: &Path,
    mc: &str,
    manifest: &mut Option<Vec<MojangVersion>>,
) -> Result<String, String> {
    let key = version_key(mc);
    if key.first() == Some(&1) && key < vec![1, 12, 2] {
        return Err("Otomatik Forge kurulumu 1.12.2 ve sonrası için çalışıyor.".to_string());
    }

    emit_progress(app, "loader", 0, 1, format!("Forge {} aranıyor...", mc));
    let promos = get_json(client, "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json").await?;
    let forge = promos["promos"][format!("{}-recommended", mc)]
        .as_str()
        .or_else(|| promos["promos"][format!("{}-latest", mc)].as_str())
        .ok_or_else(|| format!("{} için henüz Forge yayınlanmamış.", mc))?;

    let full = format!("{}-{}", mc, forge);
    let installers = get_user_data_dir().join("installers");
    let jar = installers.join(format!("forge-{}-installer.jar", full));
    let url = format!(
        "https://maven.minecraftforge.net/net/minecraftforge/forge/{0}/forge-{0}-installer.jar",
        full
    );
    emit_progress(app, "loader", 0, 1, format!("Forge {} indiriliyor...", forge));
    download_to_file(client, &url, &jar, None).await?;

    let vanilla = ensure_version_json(client, root, mc, manifest).await?;
    let major = required_java_major(mc, vanilla["javaVersion"]["majorVersion"].as_u64().map(|v| v as u32));
    let java = ensure_java_runtime(app, client, None, major).await?;

    // Forge installer bu dosyayı görmeden kurulum yapmıyor
    let profiles = root.join("launcher_profiles.json");
    if !profiles.exists() {
        fs::write(&profiles, r#"{"profiles":{},"version":3}"#).map_err(|e| e.to_string())?;
    }

    emit_progress(app, "loader", 0, 1, "Forge kuruluyor (birkaç dakika sürebilir)...".to_string());
    let mut cmd = tokio::process::Command::new(&java.path);
    cmd.current_dir(&installers)
        .arg("-jar")
        .arg(&jar)
        .arg("--installClient")
        .arg(root)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true); // Durdur'a basılırsa installer da kapanır
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);

    let mut child = cmd.spawn().map_err(|e| format!("Forge installer açılamadı: {}", e))?;
    if let Some(out) = child.stdout.take() {
        let mut lines = BufReader::new(out).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            emit_log(app, "data", format!("[Forge] {}", line));
        }
    }
    let status = child.wait().await.map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("Forge kurulumu başarısız oldu. Konsoldaki [Forge] satırlarına bak.".to_string());
    }

    find_installed(root, mc, "forge").ok_or_else(|| "Forge kuruldu ama profil bulunamadı.".to_string())
}

#[cfg(test)]
mod tests {
    use super::version_key;

    #[test]
    fn newer_build_wins() {
        assert!(version_key("1.20.1-forge-47.3.10") > version_key("1.20.1-forge-47.3.9"));
    }
}
