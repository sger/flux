use std::{
    fs,
    path::{Component, Path, PathBuf},
    sync::OnceLock,
};

use sha2::{Digest, Sha256};

/// Format of every cache artifact's header (`.fxc`, `.fxm`, `.flxi`, `.fno`,
/// store units, roots cache). Bump it only when a reader can no longer reach
/// the build id in an artifact.
///
/// A change to what the compiler emits needs no bump: `compiler_build_id()`
/// changes with every rebuild (KI-079, proposal 0204). The per-epoch notes up
/// to 145 are in git history.
pub const CACHE_FORMAT: u16 = 145;

/// Identity of the *build* that produced this compiler, not just its released
/// version number.
///
/// Every cache key and every cached-artifact metadata record embeds this
/// string. `CARGO_PKG_VERSION` alone is not enough: two builds of the same
/// version — a rebuild after a source change, or the same source built with
/// and without `--features llvm` — produce different compilers that would
/// otherwise share cache entries, so a module compiled by an earlier build is
/// reused verbatim and the current compiler's diagnostics are never reported
/// (see KI-079).
///
/// The fingerprint is the executable's path, length and modification time,
/// which is stable for a given build and changes whenever Cargo relinks. The
/// file is deliberately not hashed: a debug binary is hundreds of megabytes and
/// this runs on every invocation. Set `FLUX_BUILD_ID` to pin the value when a
/// reproducible key is wanted across machines.
pub fn compiler_build_id() -> &'static str {
    static BUILD_ID: OnceLock<String> = OnceLock::new();
    BUILD_ID.get_or_init(|| {
        if let Ok(pinned) = std::env::var("FLUX_BUILD_ID")
            && !pinned.is_empty()
        {
            return pinned;
        }
        match current_exe_fingerprint() {
            Some(fingerprint) => format!("{}+{fingerprint}", env!("CARGO_PKG_VERSION")),
            // An unreadable executable is not a reason to refuse to run. The
            // result is the old behaviour: keyed by version alone.
            None => env!("CARGO_PKG_VERSION").to_string(),
        }
    })
}

fn current_exe_fingerprint() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let metadata = fs::metadata(&exe).ok()?;
    let modified = metadata.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    let mut hasher = Sha256::new();
    hasher.update(exe.to_string_lossy().as_bytes());
    hasher.update([0]);
    hasher.update(metadata.len().to_le_bytes());
    hasher.update(modified.as_nanos().to_le_bytes());
    Some(crate::shared::hex::encode(&hasher.finalize())[..16].to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheLayout {
    root: PathBuf,
    interfaces: PathBuf,
    lto: bool,
}

impl CacheLayout {
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The interfaces of modules built with this build's settings.
    pub fn interfaces_dir(&self) -> &Path {
        &self.interfaces
    }

    pub fn vm_dir(&self) -> PathBuf {
        self.root.join("vm")
    }

    pub fn native_dir(&self) -> PathBuf {
        self.root.join(if self.lto { NATIVE_LTO_DIR } else { NATIVE_DIR })
    }

    /// The same cache for a build with link-time optimization, whose objects
    /// hold LLVM bitcode and not machine code.
    pub fn for_lto(self) -> Self {
        Self { lto: true, ..self }
    }

    pub fn is_lto(&self) -> bool {
        self.lto
    }

    /// The records of what each program was last linked from. Every build has
    /// the same folder: two that write one file must see each other's record.
    pub fn link_records_dir(&self) -> PathBuf {
        self.root.join(NATIVE_DIR).join("linked")
    }
}

pub const NATIVE_DIR: &str = "native";
pub const NATIVE_LTO_DIR: &str = "native-lto";

/// `settings_hash` hashes the settings of the whole build.
///
/// @KI-374: interfaces have a folder per set of settings, because one shared
/// file was overwritten by every build with other settings. The folder is not
/// chosen by a module's own strictness, since `Flow` modules are never strict
/// and their importers must still find them.
pub fn resolve_cache_layout(
    entry_file: &Path,
    cache_dir: Option<&Path>,
    settings_hash: &[u8; 32],
) -> CacheLayout {
    let root = resolve_cache_root(entry_file, cache_dir);
    let interfaces = all_interfaces_dir(&root).join(hex_prefix(settings_hash, 8));
    CacheLayout { root, interfaces, lto: false }
}

/// Holds one folder of interfaces per set of build settings.
pub fn all_interfaces_dir(cache_root: &Path) -> PathBuf {
    cache_root.join("interfaces")
}

pub fn resolve_cache_root(entry_file: &Path, cache_dir: Option<&Path>) -> PathBuf {
    if let Some(dir) = cache_dir {
        return absolutize(dir);
    }

    if let Some(project_root) = find_project_root(entry_file) {
        return project_root.join("target").join("flux");
    }

    entry_directory(entry_file).join(".flux").join("cache")
}

/// Locate the project root by walking up from `entry_file`.
///
/// A Flux package normally roots at its nearest `flux.toml`. When that
/// package is named by an ancestor workspace, the workspace manifest wins so
/// all members share cache and lockfile state.
///
/// `Cargo.toml` remains a fallback purely for the compiler's own test corpus,
/// which runs `.flx` fixtures from inside this Rust checkout and has no
/// `flux.toml` of its own. It is consulted only after the whole ancestor chain
/// has been searched for `flux.toml`, so a Flux project nested in a Rust
/// workspace still roots at its own manifest.
pub fn find_project_root(entry_file: &Path) -> Option<PathBuf> {
    let nearest = find_marker_upwards(entry_file, "flux.toml");
    nearest
        .as_ref()
        .and_then(|root| workspace_root_for(root))
        .or(nearest)
        .or_else(|| find_marker_upwards(entry_file, "Cargo.toml"))
}

/// Locate the nearest package manifest, even when it belongs to a workspace.
/// This is used for selecting the member's entry target; [`find_project_root`]
/// remains the workspace-wide cache and lockfile root.
pub fn find_package_root(entry_file: &Path) -> Option<PathBuf> {
    find_marker_upwards(entry_file, "flux.toml")
}

fn workspace_root_for(package_root: &Path) -> Option<PathBuf> {
    let mut current = package_root.to_path_buf();
    loop {
        if current.join("flux.toml").is_file()
            && current != package_root
            && workspace_contains(&current, package_root)
        {
            return Some(current);
        }
        if !current.pop() {
            return None;
        }
    }
}

/// Small, deliberately conservative reader used only for root discovery. The
/// authoritative TOML parser remains Flume; accepting only a normal
/// `members = ["..."]` declaration here avoids making cache-root discovery a
/// second manifest parser.
fn workspace_contains(workspace_root: &Path, package_root: &Path) -> bool {
    let Ok(text) = fs::read_to_string(workspace_root.join("flux.toml")) else {
        return false;
    };
    let relative = package_root
        .strip_prefix(workspace_root)
        .ok()
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    let mut in_workspace = false;
    let mut members = String::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_workspace = trimmed == "[workspace]";
        } else if in_workspace
            && (trimmed.starts_with("members")
                || (!members.is_empty() && !trimmed.starts_with(']')))
        {
            members.push_str(trimmed);
        }
    }
    members.split('"').enumerate().any(|(index, value)| {
        index % 2 == 1 && (value == relative || (relative.is_empty() && value == "."))
    })
}

fn find_marker_upwards(entry_file: &Path, marker: &str) -> Option<PathBuf> {
    let mut current = absolutize(entry_file);
    if current.is_file() {
        current.pop();
    }

    loop {
        if current.join(marker).exists() {
            return Some(current);
        }
        if !current.pop() {
            return None;
        }
    }
}

pub fn interface_cache_path(interfaces_dir: &Path, source_path: &Path) -> PathBuf {
    interfaces_dir.join(format!("{}.flxi", artifact_stem(source_path)))
}

pub fn cache_key_filename(source_path: &Path, cache_key: &[u8; 32], ext: &str) -> String {
    format!("{}-{}.{}", artifact_stem(source_path), hex_prefix(cache_key, 16), ext)
}

pub fn artifact_stem(source_path: &Path) -> String {
    let readable = source_path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(sanitize_component)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "module".to_string());
    let path_hash = short_path_hash(source_path);
    format!("{readable}-{path_hash}")
}

fn entry_directory(entry_file: &Path) -> PathBuf {
    let absolute = absolutize(entry_file);
    if absolute.is_dir() {
        absolute
    } else {
        absolute.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."))
    }
}

fn absolutize(path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }

    match std::env::current_dir() {
        Ok(cwd) => cwd.join(path),
        Err(_) => path.to_path_buf(),
    }
}

fn short_path_hash(path: &Path) -> String {
    let canonicalish = fs::canonicalize(path).unwrap_or_else(|_| absolutize(path));
    let mut hasher = Sha256::new();
    hasher.update(normalize_for_hash(&canonicalish));
    let digest = hasher.finalize();
    hex_prefix(digest.as_slice(), 12)
}

fn normalize_for_hash(path: &Path) -> String {
    let mut normalized = String::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => normalized.push_str(&prefix.as_os_str().to_string_lossy()),
            Component::RootDir => normalized.push('/'),
            Component::CurDir => normalized.push('.'),
            Component::ParentDir => normalized.push_str(".."),
            Component::Normal(part) => normalized.push_str(&part.to_string_lossy()),
        }
        normalized.push('/');
    }
    normalized
}

fn sanitize_component(input: &str) -> String {
    input
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' { ch } else { '-' })
        .collect()
}

fn hex_prefix(bytes: &[u8], len: usize) -> String {
    let mut out = String::with_capacity(len * 2);
    for b in bytes.iter().take(len) {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        all_interfaces_dir, artifact_stem, cache_key_filename, find_project_root,
        interface_cache_path, resolve_cache_layout, resolve_cache_root,
    };
    use std::path::{Path, PathBuf};

    #[test]
    fn finds_repo_root_from_nested_entry() {
        let entry = Path::new("examples/guide/arithmetic.flx");
        let root = find_project_root(entry).expect("expected Cargo project root");
        assert_eq!(root, Path::new(env!("CARGO_MANIFEST_DIR")));
    }

    #[test]
    fn resolves_repo_cache_root_to_target_flux() {
        let entry = Path::new("examples/guide/arithmetic.flx");
        let root = resolve_cache_root(entry, None);
        assert_eq!(root, Path::new(env!("CARGO_MANIFEST_DIR")).join("target/flux"));
    }

    #[test]
    fn resolves_non_cargo_cache_root_to_local_flux_cache() {
        let entry = PathBuf::from("/tmp/flux-standalone/example.flx");
        let root = resolve_cache_root(&entry, None);
        let suffix = Path::new("flux-standalone").join(".flux").join("cache");
        assert!(
            root.ends_with(&suffix),
            "expected root to end with {}, got {}",
            suffix.display(),
            root.display()
        );
    }

    #[test]
    fn explicit_cache_dir_wins() {
        let entry = Path::new("examples/guide/arithmetic.flx");
        let root = resolve_cache_root(entry, Some(Path::new("tmp/cache")));
        assert!(root.ends_with(Path::new("tmp/cache")));
    }

    #[test]
    fn each_set_of_settings_has_its_own_interfaces_ki374() {
        let source = Path::new("examples/guide/arithmetic.flx");
        let cache = Some(Path::new("tmp/flux-cache"));
        let path = |settings: u8| {
            let layout = resolve_cache_layout(source, cache, &[settings; 32]);
            interface_cache_path(layout.interfaces_dir(), source)
        };
        assert!(path(1).starts_with(all_interfaces_dir(&resolve_cache_root(source, cache))));
        assert!(path(1).to_string_lossy().ends_with(".flxi"));
        assert_eq!(path(1).file_name(), path(2).file_name());
        assert_ne!(path(1), path(2));
    }

    #[test]
    fn cache_filenames_include_path_hash_and_cache_key() {
        let filename =
            cache_key_filename(Path::new("examples/shared/Main.flx"), &[0xabu8; 32], "fxm");
        assert!(filename.starts_with("Main-"));
        assert!(filename.ends_with(".fxm"));
        assert!(filename.contains("-abababababababababababababababab."));
    }

    #[test]
    fn artifact_stem_changes_for_same_basename_in_different_dirs() {
        let a = artifact_stem(Path::new("examples/alpha/Main.flx"));
        let b = artifact_stem(Path::new("examples/beta/Main.flx"));
        assert_ne!(a, b);
    }
}
