//! Font loading helpers, including Android's system fallback faces.
//!
//! `fontdb` does not scan Android's `/system/fonts` directory, so Android
//! builds carry the core terminal/UI/Persian faces in the APK and load a
//! bounded selection of system fonts (emoji, CJK, Nerd/symbol and Arabic
//! coverage) for glyph fallback.

#[cfg(any(target_os = "android", test))]
use glyphon::cosmic_text::Fallback;
use glyphon::fontdb;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(target_os = "android")]
use std::sync::{Arc, OnceLock};
#[cfg(any(target_os = "android", test))]
use unicode_script::Script;

/// Directories that hold platform fonts on Android and many vendor ROMs.
pub const ANDROID_FONT_DIRS: &[&str] = &[
    "/system/fonts",
    "/system_ext/fonts",
    "/product/fonts",
    "/vendor/fonts",
    "/odm/fonts",
];

/// Per-file and total ceilings keep lazy fallback loading predictable on
/// phones. Fallback faces are read in the background after the first frame.
pub const MAX_SINGLE_FONT_BYTES: u64 = 48 * 1024 * 1024;
pub const MAX_TOTAL_FONT_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_FONT_FILES: usize = 16;
/// Keep the fallback budget spread across categories instead of filling it
/// with dozens of CJK/symbol variants.
pub const MAX_FILES_PER_PRIORITY: usize = 2;
/// Emoji needs a little more room than other categories: platforms often ship
/// several faces (full CBDT/sbix bitmap, a flags-only bitmap, and a COLR face).
/// Keeping up to four lets a full bitmap face win without starving CJK.
pub const MAX_EMOJI_FILES: usize = 4;

/// Core faces bundled into Android builds. The renderer requests weight 500
/// (regular UI/terminal text) and 700 (bold), plus italic styles, so the
/// JetBrains Mono Regular (400) face is intentionally omitted (about 141 KiB
/// saved in the APK). Vazirmatn ships as one variable face; fontdb selects it
/// for the 500/700 UI requests as the nearest embedded face.
#[cfg(any(target_os = "android", test))]
const EMBEDDED_FONTS: &[&[u8]] = &[
    include_bytes!("../../../assets/fonts/JetBrainsMono-Medium.otf"),
    include_bytes!("../../../assets/fonts/JetBrainsMono-Bold.otf"),
    include_bytes!("../../../assets/fonts/JetBrainsMono-Italic.otf"),
    include_bytes!("../../../assets/fonts/JetBrainsMono-BoldItalic.otf"),
    include_bytes!("../../../assets/fonts/Vazirmatn.ttf"),
];

pub fn is_supported_font_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "ttf" | "otf" | "ttc" | "otc"
    )
}

/// Lightweight SFNT table-presence probe. Only the header and table directory
/// are read, so classifying a 20 MB emoji face costs a few hundred bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SfntTables {
    cbdt: bool,
    cblc: bool,
    sbix: bool,
    colr: bool,
}

fn read_sfnt_tables(path: &Path) -> SfntTables {
    use std::io::Read;

    const MAX_HEADER_BYTES: u64 = 16 * 1024;
    let Ok(file) = fs::File::open(path) else {
        return SfntTables::default();
    };
    let mut data = Vec::new();
    if file.take(MAX_HEADER_BYTES).read_to_end(&mut data).is_err() || data.len() < 12 {
        return SfntTables::default();
    }
    let mut base = 0usize;
    if &data[0..4] == b"ttcf" {
        if data.len() < 16 {
            return SfntTables::default();
        }
        let num_fonts = u32::from_be_bytes([data[8], data[9], data[10], data[11]]);
        if num_fonts == 0 {
            return SfntTables::default();
        }
        base = u32::from_be_bytes([data[12], data[13], data[14], data[15]]) as usize;
    }
    if base + 12 > data.len() {
        return SfntTables::default();
    }
    let num_tables = u16::from_be_bytes([data[base + 4], data[base + 5]]) as usize;
    let mut tables = SfntTables::default();
    for index in 0..num_tables {
        let record = base + 12 + index * 16;
        if record + 4 > data.len() {
            break;
        }
        match &data[record..record + 4] {
            b"CBDT" => tables.cbdt = true,
            b"CBLC" => tables.cblc = true,
            b"sbix" => tables.sbix = true,
            b"COLR" => tables.colr = true,
            _ => {}
        }
    }
    tables
}

/// Sort rank within the emoji category. Full bitmap emoji faces (CBDT/CBLC or
/// sbix) render reliably in the bitmap/SDF-atlas pipeline, while COLR/CPAL
/// vector faces can draw blank here. Flags-only bitmap faces render their
/// subset and are preferred over a COLR-only face.
fn emoji_rank(path: &Path) -> u8 {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let tables = read_sfnt_tables(path);
    let bitmap = tables.cbdt || tables.cblc || tables.sbix;
    let flags_only = name.contains("flag");
    if flags_only {
        1
    } else if bitmap {
        0
    } else if tables.colr {
        2
    } else if name.contains("legacy") || name.contains("samsung") {
        // Truncated/synthetic probe fallback: known full-coverage faces.
        0
    } else {
        2
    }
}

/// Lower priority values load first so emoji, CJK and symbol fallback fonts
/// win the remaining memory budget on crowded system partitions.
pub fn font_priority(path: &Path) -> u8 {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if name.contains("emoji") {
        0
    } else if name.contains("cjk") || name.contains("fallback") || name.contains("sourcehan") {
        1
    } else if name.starts_with("droid") {
        2
    } else if name.contains("nerd") || name.contains("symbol") || name.contains("powerline") {
        3
    } else if name.contains("arabic") || name.contains("naskh") || name.contains("vazir") {
        4
    } else {
        5
    }
}

/// Enumerate readable, supported system font files within limits, ordered by
/// fallback importance. Symlinks to regular font files are followed (Android
/// ships emoji/CJK faces as symlinks), with canonical-path deduplication and
/// cycle protection; special files and broken/cyclic links are ignored.
pub fn collect_font_files(
    dirs: &[PathBuf],
    max_total: u64,
    max_files: usize,
) -> Vec<(PathBuf, u64)> {
    let mut candidates: Vec<(u8, u8, String, PathBuf, PathBuf, u64)> = Vec::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !is_supported_font_path(&path) {
                continue;
            }
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let size = meta.len();
            if size == 0 || size > MAX_SINGLE_FONT_BYTES {
                continue;
            }
            let Ok(canonical) = fs::canonicalize(&path) else {
                continue;
            };
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_string();
            let priority = font_priority(&path);
            let rank = if priority == 0 { emoji_rank(&path) } else { 0 };
            candidates.push((priority, rank, name, path, canonical, size));
        }
    }
    candidates.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    let mut total = 0u64;
    let mut per_priority = [0usize; 6];
    for (priority, _, _, path, canonical, size) in candidates {
        if !seen.insert(canonical) {
            continue;
        }
        let slot = usize::from(priority.min(5));
        let cap = if priority == 0 {
            MAX_EMOJI_FILES
        } else {
            MAX_FILES_PER_PRIORITY
        };
        if files.len() >= max_files
            || per_priority[slot] >= cap
            || total.saturating_add(size) > max_total
        {
            continue;
        }
        per_priority[slot] += 1;
        total += size;
        files.push((path, size));
    }
    files
}

/// Load collected font files into the font database, returning how many were
/// accepted. Files are re-checked against `max_bytes` before reading.
pub fn load_font_files(
    db: &mut fontdb::Database,
    files: &[(PathBuf, u64)],
    max_bytes: u64,
) -> usize {
    let mut loaded = 0;
    for (path, expected) in files {
        if *expected > max_bytes {
            continue;
        }
        let Ok(bytes) = fs::read(path) else {
            continue;
        };
        if bytes.is_empty() || bytes.len() as u64 > max_bytes {
            continue;
        }
        db.load_font_data(bytes);
        loaded += 1;
    }
    loaded
}

/// Load Android system fallback fonts from `dirs` using the platform budgets.
pub fn load_fallback_font_dirs(db: &mut fontdb::Database, dirs: &[PathBuf]) -> usize {
    let files = collect_font_files(dirs, MAX_TOTAL_FONT_BYTES, MAX_FONT_FILES);
    load_font_files(db, &files, MAX_SINGLE_FONT_BYTES)
}

/// Rank families for cosmic-text's fallback list. The embedded Persian face
/// comes first, followed by emoji, CJK, symbols/Nerd and Arabic coverage.
#[cfg(any(target_os = "android", test))]
fn family_priority(name: &str) -> u8 {
    let lower = name.to_ascii_lowercase();
    if lower == "vazirmatn" {
        0
    } else if lower.contains("emoji") {
        1
    } else if lower.contains("cjk")
        || lower.contains("source han")
        || lower.contains("sourcehan")
        || lower.contains("fallback")
    {
        2
    } else if lower.starts_with("droid") {
        3
    } else if lower.contains("nerd") || lower.contains("symbol") || lower.contains("powerline") {
        4
    } else if lower.contains("arabic") || lower.contains("naskh") {
        5
    } else {
        6
    }
}

#[cfg(any(target_os = "android", test))]
fn prioritized_families<I: IntoIterator<Item = String>>(names: I) -> Vec<String> {
    let mut unique: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    for name in names {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed == "JetBrains Mono" {
            continue;
        }
        if seen.insert(trimmed.to_string()) {
            unique.push(trimmed.to_string());
        }
    }
    unique.sort_by_key(|a| (family_priority(a), a.to_ascii_lowercase()));
    unique
}

/// Ordered fallback families handed to cosmic-text. `Fallback` needs
/// `'static` slices, so the names are leaked once for the app's lifetime.
#[cfg(any(target_os = "android", test))]
#[derive(Clone)]
pub struct OrderedFallback {
    families: &'static [&'static str],
}

#[cfg(any(target_os = "android", test))]
impl OrderedFallback {
    #[cfg(target_os = "android")]
    fn from_db(db: &fontdb::Database) -> Self {
        let names = prioritized_families(
            db.faces()
                .flat_map(|face| face.families.iter().map(|(name, _)| name.clone())),
        );
        let leaked: Vec<&'static str> = names
            .into_iter()
            .map(|name| &*Box::leak(name.into_boxed_str()))
            .collect();
        Self {
            families: Box::leak(leaked.into_boxed_slice()),
        }
    }

    #[cfg(test)]
    fn empty() -> Self {
        Self { families: &[] }
    }
}

#[cfg(any(target_os = "android", test))]
impl Fallback for OrderedFallback {
    fn common_fallback(&self) -> &[&'static str] {
        self.families
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        &[]
    }

    fn script_fallback(&self, _script: Script, _locale: &str) -> &[&'static str] {
        &[]
    }
}

/// Best-effort locale for cosmic-text fallback selection (`en-US` default).
#[cfg(target_os = "android")]
fn system_locale() -> String {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        let Ok(value) = std::env::var(key) else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() || value == "C" || value == "POSIX" {
            continue;
        }
        let base = value.split(['.', '@']).next().unwrap_or(value);
        if base.is_empty() {
            continue;
        }
        return base.replace('_', "-");
    }
    "en-US".to_string()
}

/// Read the bounded Android system fallback fonts off the UI thread. The
/// caller swaps the resulting bytes into a fresh `FontSystem` after the first
/// frame so cold start never blocks on slow `/system/fonts` partitions.
#[cfg(target_os = "android")]
fn read_android_system_font_data() -> Vec<Vec<u8>> {
    let dirs: Vec<PathBuf> = ANDROID_FONT_DIRS.iter().map(PathBuf::from).collect();
    let files = collect_font_files(&dirs, MAX_TOTAL_FONT_BYTES, MAX_FONT_FILES);
    let mut loaded = Vec::with_capacity(files.len());
    let mut total = 0u64;
    for (path, expected) in files {
        if expected > MAX_SINGLE_FONT_BYTES || total.saturating_add(expected) > MAX_TOTAL_FONT_BYTES
        {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        if bytes.is_empty()
            || bytes.len() as u64 > MAX_SINGLE_FONT_BYTES
            || total.saturating_add(bytes.len() as u64) > MAX_TOTAL_FONT_BYTES
        {
            continue;
        }
        total += bytes.len() as u64;
        loaded.push(bytes);
    }
    loaded
}

#[cfg(target_os = "android")]
type SharedFontBytes = Arc<Vec<u8>>;

#[cfg(target_os = "android")]
static ANDROID_SYSTEM_FONT_BYTES: OnceLock<Vec<SharedFontBytes>> = OnceLock::new();

#[cfg(target_os = "android")]
static ANDROID_EMBEDDED_FONT_DB: OnceLock<(fontdb::Database, OrderedFallback)> = OnceLock::new();

#[cfg(target_os = "android")]
static ANDROID_FULL_FONT_DB: OnceLock<(fontdb::Database, OrderedFallback)> = OnceLock::new();

/// Shared handle to the bounded system fallback font bytes. The disk read is
/// performed once per process and reused across renderer recreations, while
/// the font database references the same allocations.
#[cfg(target_os = "android")]
fn cached_android_system_font_bytes() -> &'static [SharedFontBytes] {
    ANDROID_SYSTEM_FONT_BYTES
        .get_or_init(|| {
            read_android_system_font_data()
                .into_iter()
                .map(Arc::new)
                .collect()
        })
        .as_slice()
}

/// Read (or return the already-cached) bounded Android system fallback fonts.
#[cfg(target_os = "android")]
pub fn load_android_system_font_data() -> Vec<Vec<u8>> {
    cached_android_system_font_bytes()
        .iter()
        .map(|bytes| bytes.as_ref().clone())
        .collect()
}

/// Load/cache Android system fallback bytes in the background and return the
/// number of fonts loaded.
#[cfg(target_os = "android")]
pub(crate) fn cache_android_system_font_data() -> usize {
    cached_android_system_font_bytes().len()
}

/// Whether system font bytes have already been loaded (or probed once), so a
/// new renderer can use the cached database without spawning another loader.
#[cfg(target_os = "android")]
pub fn android_system_fonts_cached() -> bool {
    ANDROID_SYSTEM_FONT_BYTES.get().is_some()
}

#[cfg(target_os = "android")]
struct SharedFontSource(SharedFontBytes);

#[cfg(target_os = "android")]
impl AsRef<[u8]> for SharedFontSource {
    fn as_ref(&self) -> &[u8] {
        self.0.as_slice()
    }
}

#[cfg(target_os = "android")]
fn build_android_font_database(
    system_fonts: &[SharedFontBytes],
) -> (fontdb::Database, OrderedFallback) {
    let mut db = fontdb::Database::new();
    for data in EMBEDDED_FONTS {
        db.load_font_data(data.to_vec());
    }
    for bytes in system_fonts {
        // Share the cached allocation instead of copying up to 64MB again.
        db.load_font_source(fontdb::Source::Binary(Arc::new(SharedFontSource(
            Arc::clone(bytes),
        ))));
    }
    db.set_monospace_family("JetBrains Mono");
    db.set_sans_serif_family("Vazirmatn");
    db.set_serif_family("Vazirmatn");
    let fallback = OrderedFallback::from_db(&db);
    (db, fallback)
}

#[cfg(target_os = "android")]
fn android_font_system_from_cached(
    cached: &(fontdb::Database, OrderedFallback),
) -> glyphon::FontSystem {
    glyphon::FontSystem::new_with_locale_and_db_and_fallback(
        system_locale(),
        cached.0.clone(),
        cached.1.clone(),
    )
}

#[cfg(target_os = "android")]
fn full_android_font_database() -> &'static (fontdb::Database, OrderedFallback) {
    ANDROID_FULL_FONT_DB
        .get_or_init(|| build_android_font_database(cached_android_system_font_bytes()))
}

/// Derive a font system from the cached database and fallback names. The
/// `Box::leak` inside `OrderedFallback::from_db` happens at most once per
/// cached database (embedded and full), never on every renderer recreation.
#[cfg(target_os = "android")]
fn build_android_font_system(system_fonts_loaded: bool) -> glyphon::FontSystem {
    let cached = if system_fonts_loaded {
        full_android_font_database()
    } else {
        ANDROID_EMBEDDED_FONT_DB.get_or_init(|| build_android_font_database(&[]))
    };
    android_font_system_from_cached(cached)
}

/// Initial Android font database with only the APK-bundled faces so the first
/// frame can render immediately; system fallbacks are merged in later. Once
/// system fonts have been loaded (or probed) this returns the cached full
/// database so renderer recreations never re-read `/system/fonts`.
#[cfg(target_os = "android")]
pub fn android_font_system() -> glyphon::FontSystem {
    build_android_font_system(ANDROID_SYSTEM_FONT_BYTES.get().is_some())
}

/// Rebuild the Android font database with the background-loaded fallback
/// faces included.
#[cfg(target_os = "android")]
pub fn android_font_system_with_extra(extra: Vec<Vec<u8>>) -> glyphon::FontSystem {
    let shared: Vec<SharedFontBytes> = extra.into_iter().map(Arc::new).collect();
    let _ = ANDROID_SYSTEM_FONT_BYTES.set(shared);
    build_android_font_system(true)
}

/// Font system using the cached system-font bytes after the background loader
/// reports completion (no extra copies or disk reads).
#[cfg(target_os = "android")]
pub(crate) fn android_font_system_with_cached_extra() -> glyphon::FontSystem {
    build_android_font_system(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "darky-font-test-{tag}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn font_files_are_filtered_prioritized_and_capped() {
        let dir = temp_dir("collect");
        let files = [
            ("NotoSans-Regular.ttf", vec![0u8; 10]),
            ("NotoColorEmoji.ttf", vec![0u8; 12]),
            ("NotoSansCJK-Regular.ttc", vec![0u8; 14]),
            ("README.txt", vec![0u8; 4]),
            ("broken.TTF", vec![0u8; 0]),
        ];
        for (name, bytes) in files {
            fs::write(dir.join(name), bytes).expect("write test font");
        }
        let collected = collect_font_files(std::slice::from_ref(&dir), 40, 8);
        let names: Vec<String> = collected
            .iter()
            .map(|(path, _)| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names[0], "NotoColorEmoji.ttf");
        assert_eq!(names[1], "NotoSansCJK-Regular.ttc");
        assert_eq!(names[2], "NotoSans-Regular.ttf");
        assert_eq!(names.len(), 3);

        let capped = collect_font_files(std::slice::from_ref(&dir), 27, 8);
        assert_eq!(capped.len(), 2);
        assert_eq!(capped.iter().map(|(_, size)| *size).sum::<u64>(), 26);

        let limited = collect_font_files(std::slice::from_ref(&dir), 100, 1);
        assert_eq!(limited.len(), 1);
        assert_eq!(limited[0].0.file_name().unwrap(), "NotoColorEmoji.ttf");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn android_clock_does_not_displace_cjk_fallback() {
        let dir = temp_dir("android-clock");
        for name in [
            "AndroidClock.ttf",
            "DroidSansMono.ttf",
            "NotoSansCJK-Regular.ttc",
        ] {
            fs::write(dir.join(name), vec![0u8; 8]).expect("write test font");
        }
        let collected = collect_font_files(std::slice::from_ref(&dir), 1024, 2);
        let names: Vec<String> = collected
            .iter()
            .map(|(path, _)| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["NotoSansCJK-Regular.ttc", "DroidSansMono.ttf"]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn system_fallback_fonts_load_into_font_database() {
        let dir = temp_dir("load");
        let jetbrains = EMBEDDED_FONTS[0];
        fs::write(dir.join("CustomSystemMono.otf"), jetbrains).expect("write font");
        let mut db = fontdb::Database::new();
        assert_eq!(db.faces().count(), 0);
        let loaded = load_fallback_font_dirs(&mut db, std::slice::from_ref(&dir));
        assert_eq!(loaded, 1);
        assert!(db.faces().any(|face| face
            .families
            .iter()
            .any(|(name, _)| name == "JetBrains Mono")));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn fallback_families_are_prioritized() {
        let families = prioritized_families([
            "DejaVu Sans".to_string(),
            "Noto Sans Arabic".to_string(),
            "Noto Sans CJK JP".to_string(),
            "Noto Color Emoji".to_string(),
            "Symbols Nerd Font".to_string(),
            "Vazirmatn".to_string(),
            "DejaVu Sans".to_string(),
            "JetBrains Mono".to_string(),
        ]);
        assert_eq!(
            families,
            vec![
                "Vazirmatn",
                "Noto Color Emoji",
                "Noto Sans CJK JP",
                "Symbols Nerd Font",
                "Noto Sans Arabic",
                "DejaVu Sans",
            ]
        );
        let fallback = OrderedFallback::empty();
        assert!(fallback.common_fallback().is_empty());
        assert!(fallback.forbidden_fallback().is_empty());
        assert!(fallback.script_fallback(Script::Arabic, "fa-IR").is_empty());
    }

    #[test]
    fn each_priority_is_capped_when_collecting_fallback_fonts() {
        let dir = temp_dir("priority-cap");
        for name in [
            "NotoColorEmoji.ttf",
            "NotoColorEmoji-2.ttf",
            "NotoColorEmoji-3.ttf",
            "NotoColorEmoji-4.ttf",
        ] {
            fs::write(dir.join(name), vec![0u8; 8]).expect("write font");
        }
        let collected = collect_font_files(std::slice::from_ref(&dir), 1024, 16);
        assert_eq!(collected.len(), MAX_EMOJI_FILES);
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_fonts_are_followed_and_deduplicated() {
        use std::os::unix::fs::symlink;

        let target_dir = temp_dir("symlink-target");
        let fonts_dir = temp_dir("symlink-fonts");
        let real = target_dir.join("NotoColorEmoji-Real.ttf");
        fs::write(&real, vec![0u8; 12]).expect("write real font");
        symlink(&real, fonts_dir.join("NotoColorEmoji.ttf")).expect("emoji symlink");
        symlink(&real, fonts_dir.join("ZDuplicate.ttf")).expect("duplicate symlink");
        symlink(fonts_dir.join("missing.ttf"), fonts_dir.join("Broken.ttf"))
            .expect("broken symlink");
        symlink(&fonts_dir, fonts_dir.join("CycleDir.ttf")).expect("directory/cycle symlink");

        let collected = collect_font_files(std::slice::from_ref(&fonts_dir), 1024, 16);
        assert_eq!(collected.len(), 1);
        assert_eq!(collected[0].0.file_name().unwrap(), "NotoColorEmoji.ttf");
        let _ = fs::remove_dir_all(fonts_dir);
        let _ = fs::remove_dir_all(target_dir);
    }

    fn sfnt_with_tables(tags: &[&[u8; 4]]) -> Vec<u8> {
        let mut out = vec![0u8; 12];
        out[4..6].copy_from_slice(&(tags.len() as u16).to_be_bytes());
        for tag in tags {
            let mut record = [0u8; 16];
            record[..4].copy_from_slice(*tag);
            out.extend_from_slice(&record);
        }
        out
    }

    #[test]
    fn sfnt_table_probe_classifies_bitmap_and_colr_faces() {
        let dir = temp_dir("sfnt");
        fs::write(
            dir.join("FullBitmap.ttf"),
            sfnt_with_tables(&[b"CBDT", b"CBLC"]),
        )
        .unwrap();
        fs::write(dir.join("SbixBitmap.ttf"), sfnt_with_tables(&[b"sbix"])).unwrap();
        fs::write(
            dir.join("Vector.ttf"),
            sfnt_with_tables(&[b"COLR", b"CPAL"]),
        )
        .unwrap();
        fs::write(dir.join("Empty.ttf"), vec![0u8; 12]).unwrap();
        assert_eq!(
            read_sfnt_tables(&dir.join("FullBitmap.ttf")),
            SfntTables {
                cbdt: true,
                cblc: true,
                sbix: false,
                colr: false
            }
        );
        assert!(read_sfnt_tables(&dir.join("SbixBitmap.ttf")).sbix);
        assert!(read_sfnt_tables(&dir.join("Vector.ttf")).colr);
        assert_eq!(
            read_sfnt_tables(&dir.join("Empty.ttf")),
            SfntTables::default()
        );
        // A TTC header points at its first face's table directory.
        let mut ttc = vec![0u8; 16];
        ttc[..4].copy_from_slice(b"ttcf");
        ttc[8..12].copy_from_slice(&1u32.to_be_bytes());
        ttc[12..16].copy_from_slice(&16u32.to_be_bytes());
        let face = sfnt_with_tables(&[b"CBDT", b"CBLC"]);
        ttc.extend_from_slice(&face);
        fs::write(dir.join("Collection.ttc"), ttc).unwrap();
        assert!(read_sfnt_tables(&dir.join("Collection.ttc")).cbdt);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn full_bitmap_emoji_outranks_flags_and_colr_faces() {
        let dir = temp_dir("emoji-rank");
        fs::write(
            dir.join("SamsungColorEmoji.ttf"),
            sfnt_with_tables(&[b"CBDT", b"CBLC"]),
        )
        .unwrap();
        fs::write(
            dir.join("NotoColorEmojiLegacy.ttf"),
            sfnt_with_tables(&[b"CBDT", b"CBLC"]),
        )
        .unwrap();
        fs::write(
            dir.join("NotoColorEmojiFlags.ttf"),
            sfnt_with_tables(&[b"CBDT", b"CBLC"]),
        )
        .unwrap();
        fs::write(
            dir.join("NotoColorEmoji.ttf"),
            sfnt_with_tables(&[b"COLR", b"CPAL"]),
        )
        .unwrap();
        let collected = collect_font_files(std::slice::from_ref(&dir), 1024, 16);
        let names: Vec<String> = collected
            .iter()
            .map(|(path, _)| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            [
                "NotoColorEmojiLegacy.ttf",
                "SamsungColorEmoji.ttf",
                "NotoColorEmojiFlags.ttf",
                "NotoColorEmoji.ttf",
            ]
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_font_directories_are_ignored() {
        let mut db = fontdb::Database::new();
        let missing = PathBuf::from("/definitely/not/a/font/directory");
        assert_eq!(load_fallback_font_dirs(&mut db, &[missing]), 0);
    }

    #[test]
    fn embedded_android_faces_cover_renderer_weights_without_regular() {
        use fontdb::{Family, Query, Style, Weight};

        let mut db = fontdb::Database::new();
        for data in EMBEDDED_FONTS {
            db.load_font_data(data.to_vec());
        }
        assert_eq!(db.faces().count(), 5);
        assert!(
            !db.faces().any(|face| face.weight == Weight(400)
                && face.style == Style::Normal
                && face
                    .families
                    .iter()
                    .any(|(name, _)| name == "JetBrains Mono")),
            "unused JetBrains Mono Regular should not be embedded"
        );

        let query = |style: Style, weight: u16| {
            db.query(&Query {
                families: &[Family::Name("JetBrains Mono")],
                weight: Weight(weight),
                stretch: fontdb::Stretch::Normal,
                style,
            })
            .and_then(|id| db.face(id))
            .map(|face| face.post_script_name.clone())
        };
        assert_eq!(query(Style::Normal, 500).as_deref(), Some("JetBrainsMono-Medium"));
        assert_eq!(query(Style::Normal, 700).as_deref(), Some("JetBrainsMono-Bold"));
        assert_eq!(query(Style::Italic, 500).as_deref(), Some("JetBrainsMono-Italic"));
        assert_eq!(
            query(Style::Italic, 700).as_deref(),
            Some("JetBrainsMono-BoldItalic")
        );

        // Vazirmatn ships as a single variable face and is selected for both
        // regular and bold UI requests; document that fallback explicitly.
        let vazir = |weight: u16| {
            db.query(&Query {
                families: &[Family::Name("Vazirmatn")],
                weight: Weight(weight),
                stretch: fontdb::Stretch::Normal,
                style: Style::Normal,
            })
            .and_then(|id| db.face(id))
            .map(|face| face.post_script_name.clone())
        };
        assert_eq!(vazir(500).as_deref(), Some("Vazirmatn-Regular"));
        assert_eq!(vazir(700).as_deref(), Some("Vazirmatn-Regular"));

        let total: usize = EMBEDDED_FONTS.iter().map(|data| data.len()).sum();
        assert_eq!(total, 844_708, "embedded font footprint changed");
    }
}
