/** Konsol satırlarından çökmenin olası sebebini sade dille söyler. */
const RULES: [RegExp, string][] = [
  [/OutOfMemoryError/, "Oyuna ayrılan RAM yetmedi. Ayarlar > Java'dan RAM'i artır."],
  [/UnsupportedClassVersionError/, "Java sürümü uyumsuz. Ayarlar > Java'daki özel Java yolunu boşalt."],
  [
    /Incompatible mods? (found|set)|Missing or unsupported mandatory dependencies|Mod resolution (failed|encountered)|Mixin (apply|transformation).*fail/i,
    'Modlardan biri bu sürümle uyumsuz ya da gereken bir mod eksik. Son eklediğin modları Modlar sekmesinden kapatıp dene.',
  ],
  [/UnsatisfiedLinkError/, 'Oyunun sistem kütüphaneleri yüklenemedi.'],
  [/GLFW error|OpenGL|Pixel format not accelerated/i, 'Ekran kartı başlatılamadı. Ekran kartı sürücünü güncelle.'],
];

export function diagnoseCrash(lines: string[], code: number): string {
  const text = lines.join('\n');
  const hit = RULES.find(([pattern]) => pattern.test(text));
  return hit ? hit[1] : `Oyun beklenmedik şekilde kapandı (çıkış kodu ${code}). Ayrıntı konsolda.`;
}
