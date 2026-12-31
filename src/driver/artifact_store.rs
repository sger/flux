//! Content-addressed storage for compiled module artifacts.
//!
//! The compiler's ordinary cache remains project-local because its interface
//! records contain paths used for dependency validation. This store is the
//! reusable layer: an artifact is copied in after a successful build and can
//! be hydrated into a project cache on a later build. Store keys contain only
//! stable inputs (source bytes, a package-relative module name, compiler/ABI,
//! backend, and semantic inputs); paths and mtimes never enter the digest.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use sha2::{Digest, Sha256};

use crate::{
    bytecode::bytecode_cache::module_cache::is_intact,
    driver::backend::Backend,
    shared::{cache_paths, hex},
};

/// Frozen. `unit_hash` also feeds `compiler_build_id()`, which covers code
/// changes, so bump it only under the `CACHE_FORMAT` rule (proposal 0204).
pub(crate) const COMPILER_ABI: &str = "flux-fxmc-26";

pub(crate) fn store_root() -> PathBuf {
    // Unit tests that compile must leave the user's own store alone.
    if cfg!(test) {
        return Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-scratch/unit-store");
    }
    let home = std::env::var_os("FLUX_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|p| p.join(".flux")))
        .unwrap_or_else(|| PathBuf::from(".flux"));
    home.join("store")
}

fn backend_name(backend: Backend) -> &'static str {
    match backend {
        Backend::Vm => "vm",
        Backend::Native => "native",
    }
}

/// Compute a stable module-unit hash. `deps` should contain interface
/// fingerprints for direct imports; sorting makes the digest independent of
/// traversal order.
pub(crate) fn unit_hash(
    source_path: &Path,
    source: &str,
    compiler_cache_key: &[u8; 32],
    backend: Backend,
    deps: &[(String, String)],
) -> String {
    let (package, relative) = package_identity(source_path);
    let mut hasher = Sha256::new();
    feed(&mut hasher, "format", &cache_paths::CACHE_FORMAT.to_string());
    feed(&mut hasher, "compiler-abi", COMPILER_ABI);
    feed(&mut hasher, "compiler-version", cache_paths::compiler_build_id());
    feed(&mut hasher, "backend", backend_name(backend));
    feed(&mut hasher, "package", &package);
    feed(&mut hasher, "relative-source", &relative);
    hasher.update(b"source\0");
    hasher.update(source.as_bytes());
    hasher.update(b"cache-key\0");
    hasher.update(compiler_cache_key);
    let mut sorted = deps.to_vec();
    sorted.sort();
    for (path, fingerprint) in sorted {
        // The dependency path is only a label within the package graph. It is
        // normalized to the basename-relative identity before hashing.
        feed(&mut hasher, "dependency", &stable_dependency_label(&path));
        feed(&mut hasher, "fingerprint", &fingerprint);
    }
    hex::encode(&hasher.finalize())
}

fn feed(hasher: &mut Sha256, label: &str, value: &str) {
    hasher.update(label.as_bytes());
    hasher.update([0]);
    hasher.update(value.as_bytes());
    hasher.update([0]);
}

fn stable_dependency_label(path: &str) -> String {
    Path::new(path).file_name().and_then(|name| name.to_str()).unwrap_or(path).to_string()
}

fn package_identity(path: &Path) -> (String, String) {
    let absolute = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut current = absolute.parent().map(Path::to_path_buf);
    while let Some(dir) = current {
        let manifest = dir.join("flux.toml");
        if manifest.is_file() {
            let text = fs::read_to_string(&manifest).unwrap_or_default();
            let package = manifest_string(&text, "name").unwrap_or_else(|| "package".into());
            let relative = absolute
                .strip_prefix(&dir)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|| path.file_name().unwrap_or_default().to_string_lossy().into());
            return (package, relative);
        }
        current = dir.parent().map(Path::to_path_buf);
    }
    ("package".into(), path.file_name().unwrap_or_default().to_string_lossy().into())
}

fn manifest_string(text: &str, key: &str) -> Option<String> {
    let in_package = text.lines().scan(false, |inside, line| {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            *inside = trimmed == "[package]";
        }
        Some((*inside, trimmed.to_string()))
    });
    for (inside, line) in in_package {
        if inside
            && let Some((left, right)) = line.split_once('=')
            && left.trim() == key
        {
            let value = right.trim().trim_matches('"');
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

fn artifact_path(hash: &str, backend: Backend) -> PathBuf {
    store_root().join(COMPILER_ABI).join(hash).join(backend_name(backend)).join("module.fxm")
}

/// Hydrate a project-local cache entry from an immutable store entry. A
/// damaged entry is deleted instead, because [`publish`] would keep it.
pub(crate) fn hydrate(local: &Path, hash: &str, backend: Backend) -> bool {
    let _timer = crate::shared::pass_times::start("find artifact");
    let source = artifact_path(hash, backend);
    if !source.is_file() || local.is_file() {
        return false;
    }
    let Ok(module) = fs::read(&source) else {
        return false;
    };
    if !is_intact(&module) {
        let _ = fs::remove_dir_all(source.parent().unwrap());
        return false;
    }
    if let Some(parent) = local.parent() {
        let _ = fs::create_dir_all(parent);
    }
    // Renamed into place, because another process that shares this cache may
    // be loading the same module.
    let incoming = local.with_extension(format!("fxm.{}.tmp", std::process::id()));
    let hydrated = fs::write(&incoming, module).is_ok() && fs::rename(&incoming, local).is_ok();
    if !hydrated {
        let _ = fs::remove_file(incoming);
    }
    hydrated
}

/// Publish a local artifact into the store. The final rename is deliberately
/// no-replace: if another process won, its artifact is adopted and ours is
/// discarded. This also avoids assuming builds are bit-for-bit reproducible.
pub(crate) fn publish(local: &Path, hash: &str, backend: Backend, reason: &str) {
    let _timer = crate::shared::pass_times::start("publish artifact");
    if !local.is_file() {
        return;
    }
    let final_file = artifact_path(hash, backend);
    if final_file.is_file() {
        return;
    }
    let incoming = store_root().join(".incoming").join(format!(
        "{}-{}-{}",
        std::process::id(),
        now_nanos(),
        hash
    ));
    let incoming_file = incoming.join("module.fxm");
    if fs::create_dir_all(incoming_file.parent().unwrap()).is_err()
        || fs::copy(local, &incoming_file).is_err()
    {
        let _ = fs::remove_dir_all(&incoming);
        return;
    }
    let _ = fs::write(incoming.join("reason.txt"), reason);
    let hash_parent = final_file.parent().and_then(Path::parent);
    if let Some(parent) = hash_parent {
        let _ = fs::create_dir_all(parent);
    }
    if fs::rename(&incoming, final_file.parent().unwrap()).is_err() {
        // The destination may have appeared between the initial check and
        // rename. The incoming directory is ours, so removing it is safe.
        let _ = fs::remove_dir_all(incoming);
    }
}

fn now_nanos() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{artifact_path, hydrate, is_intact, publish, store_root, unit_hash};
    use crate::{
        bytecode::{
            bytecode_cache::module_cache::{CachedModuleBytecode, ModuleBytecodeCache},
            debug_info::FunctionDebugInfo,
        },
        driver::backend::Backend,
    };
    use std::{fs, path::Path};

    /// Otherwise every new cache would get the damaged module, because
    /// `publish` keeps the one that is there.
    #[test]
    fn a_damaged_module_leaves_the_store() {
        let hash = format!("damaged-module-{}", std::process::id());
        let scratch = store_root().join(&hash);
        let _ = fs::remove_dir_all(&scratch);
        let stored = artifact_path(&hash, Backend::Vm);
        let bytecode = CachedModuleBytecode {
            globals: vec![],
            constants: vec![],
            instructions: vec![1, 2, 3],
            debug_info: FunctionDebugInfo::default(),
        };
        let cache = ModuleBytecodeCache::new(&scratch);
        cache.store(Path::new("Example.flx"), &[7; 32], "build", &bytecode, &[]).unwrap();
        let built = cache.cache_path(Path::new("Example.flx"), &[7; 32]);
        let good = fs::read(&built).unwrap();

        publish(&built, &hash, Backend::Vm, "test");
        let mut damaged = good.clone();
        *damaged.last_mut().unwrap() ^= 1;
        fs::write(&stored, damaged).unwrap();

        let local = scratch.join("local.fxm");
        assert!(!hydrate(&local, &hash, Backend::Vm), "a damaged module was taken");
        assert!(!local.exists());
        publish(&built, &hash, Backend::Vm, "test");
        assert!(hydrate(&local, &hash, Backend::Vm));
        assert_eq!(fs::read(&local).unwrap(), good);

        let _ = fs::remove_dir_all(scratch);
        let _ = fs::remove_dir_all(stored.parent().and_then(Path::parent).unwrap());
    }

    /// Another process may be waiting for the same file, and would fail to
    /// link the module if it read half of it.
    #[test]
    fn a_module_from_the_store_appears_whole() {
        let hash = format!("whole-module-{}", std::process::id());
        let scratch = store_root().join(&hash);
        let _ = fs::remove_dir_all(&scratch);
        let bytecode = CachedModuleBytecode {
            globals: vec![],
            constants: vec![],
            instructions: vec![1; 4 << 20],
            debug_info: FunctionDebugInfo::default(),
        };
        let cache = ModuleBytecodeCache::new(&scratch);
        cache.store(Path::new("Example.flx"), &[7; 32], "build", &bytecode, &[]).unwrap();
        let built = cache.cache_path(Path::new("Example.flx"), &[7; 32]);
        publish(&built, &hash, Backend::Vm, "test");

        for round in 0..50 {
            let local = scratch.join(format!("local-{round}.fxm"));
            std::thread::scope(|scope| {
                let hydrating = scope.spawn(|| hydrate(&local, &hash, Backend::Vm));
                while !hydrating.is_finished() {
                    if let Ok(seen) = fs::read(&local) {
                        assert!(is_intact(&seen), "read {} bytes in round {round}", seen.len());
                    }
                }
                assert!(hydrating.join().unwrap());
            });
        }

        let _ = fs::remove_dir_all(scratch);
        let _ = fs::remove_dir_all(artifact_path(&hash, Backend::Vm).ancestors().nth(2).unwrap());
    }

    #[test]
    fn unit_hash_ignores_absolute_project_prefix() {
        let key = [7u8; 32];
        let a = unit_hash(Path::new("/one/src/Lib.flx"), "same", &key, Backend::Vm, &[]);
        let b = unit_hash(Path::new("/two/src/Lib.flx"), "same", &key, Backend::Vm, &[]);
        assert_eq!(a, b);
    }

    #[test]
    fn unit_hash_changes_for_backend_and_compiler_key() {
        let path = Path::new("src/Lib.flx");
        let a = unit_hash(path, "same", &[1u8; 32], Backend::Vm, &[]);
        let b = unit_hash(path, "same", &[2u8; 32], Backend::Vm, &[]);
        let c = unit_hash(path, "same", &[1u8; 32], Backend::Native, &[]);
        assert_ne!(a, b);
        assert_ne!(a, c);
    }
}
