use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    bytecode::bytecode_cache::{hash_bytes, hash_cache_key},
    shared::{cache_paths, hex},
    types::module_interface::{DependencyFingerprint, DependencyMissReason},
};

pub const NATIVE_MODULE_CACHE_FORMAT_VERSION: u16 = crate::shared::cache_paths::CACHE_FORMAT;
/// Frozen. The metadata's `compiler_version` check covers code changes, so
/// bump it only under the `CACHE_FORMAT` rule (proposal 0204).
const NATIVE_CACHE_ABI_TAG: &[u8] = b"native-cache-abi-v37:a-tuple-of-constants-is-a-static-object";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeModuleArtifactMetadata {
    pub compiler_version: String,
    pub format_version: u16,
    pub cache_key: String,
    pub dependency_fingerprints: Vec<DependencyFingerprint>,
    pub optimize: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeModuleCacheLoadError {
    NotFound,
    InvalidMetadata,
    CompilerVersionMismatch,
    FormatVersionMismatch,
    CacheKeyMismatch,
    DependencyFingerprintMismatch {
        module_name: String,
        source_path: String,
        reason: DependencyMissReason,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeModuleArtifactInfo {
    pub object_path: PathBuf,
    pub metadata_path: PathBuf,
    pub metadata: NativeModuleArtifactMetadata,
    pub dependency_statuses: Vec<DependencyFingerprintStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyFingerprintStatus {
    pub module_name: String,
    pub source_path: String,
    pub expected_fingerprint: String,
    pub current_fingerprint: Option<String>,
    pub status: DependencyStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependencyStatus {
    Ok,
    Missing,
    Stale,
}

impl NativeModuleCacheLoadError {
    pub fn message(&self) -> String {
        match self {
            Self::NotFound => "not found".into(),
            Self::InvalidMetadata => "invalid metadata".into(),
            Self::CompilerVersionMismatch => "compiler version mismatch".into(),
            Self::FormatVersionMismatch => "format version mismatch".into(),
            Self::CacheKeyMismatch => "cache key mismatch".into(),
            Self::DependencyFingerprintMismatch { module_name, source_path, reason } => {
                format!("dependency mismatch ({module_name} @ {source_path}): {}", reason.label())
            }
        }
    }
}

pub struct NativeModuleCache {
    cache_dir: PathBuf,
}

/// The key of a module's object. `layout_clashes` are the constructors that
/// the program, not the module, lays out: with none, every program shares the
/// object.
pub fn compute_native_cache_key(
    source_hash: &[u8; 32],
    semantic_config_hash: &[u8; 32],
    layout_clashes: &[String],
) -> [u8; 32] {
    let semantic_key = hash_cache_key(source_hash, semantic_config_hash);
    let abi_hash = hash_bytes(NATIVE_CACHE_ABI_TAG);
    let key = hash_cache_key(&semantic_key, &abi_hash);
    if layout_clashes.is_empty() {
        return key;
    }
    // @KI-357: such a constructor's Float fields are boxed in this program.
    hash_cache_key(&key, &hash_bytes(layout_clashes.join("\n").as_bytes()))
}

impl NativeModuleCache {
    pub fn new(cache_dir: PathBuf) -> Self {
        Self { cache_dir }
    }

    pub fn object_path(&self, source_path: &Path, cache_key: &[u8; 32]) -> PathBuf {
        self.cache_dir.join(cache_paths::cache_key_filename(source_path, cache_key, object_ext()))
    }

    pub fn metadata_path(&self, source_path: &Path, cache_key: &[u8; 32]) -> PathBuf {
        self.cache_dir.join(cache_paths::cache_key_filename(source_path, cache_key, "fno"))
    }

    pub fn store(
        &self,
        source_path: &Path,
        cache_key: &[u8; 32],
        dependency_fingerprints: Vec<DependencyFingerprint>,
        optimize: bool,
    ) -> std::io::Result<PathBuf> {
        fs::create_dir_all(&self.cache_dir)?;
        let metadata = NativeModuleArtifactMetadata {
            compiler_version: crate::shared::cache_paths::compiler_build_id().to_string(),
            format_version: NATIVE_MODULE_CACHE_FORMAT_VERSION,
            cache_key: hex::encode(cache_key),
            dependency_fingerprints,
            optimize,
        };
        let metadata_path = self.metadata_path(source_path, cache_key);
        fs::write(
            &metadata_path,
            serde_json::to_vec_pretty(&metadata).map_err(std::io::Error::other)?,
        )?;
        Ok(self.object_path(source_path, cache_key))
    }

    pub fn validate(
        &self,
        source_path: &Path,
        cache_key: &[u8; 32],
        cache_root: &Path,
    ) -> Result<PathBuf, NativeModuleCacheLoadError> {
        let metadata_path = self.metadata_path(source_path, cache_key);
        let object_path = self.object_path(source_path, cache_key);
        if !metadata_path.exists() || !object_path.exists() {
            return Err(NativeModuleCacheLoadError::NotFound);
        }
        let metadata: NativeModuleArtifactMetadata = serde_json::from_slice(
            &fs::read(&metadata_path).map_err(|_| NativeModuleCacheLoadError::InvalidMetadata)?,
        )
        .map_err(|_| NativeModuleCacheLoadError::InvalidMetadata)?;
        if metadata.compiler_version != crate::shared::cache_paths::compiler_build_id() {
            return Err(NativeModuleCacheLoadError::CompilerVersionMismatch);
        }
        if metadata.format_version != NATIVE_MODULE_CACHE_FORMAT_VERSION {
            return Err(NativeModuleCacheLoadError::FormatVersionMismatch);
        }
        if metadata.cache_key != hex::encode(cache_key) {
            return Err(NativeModuleCacheLoadError::CacheKeyMismatch);
        }
        let dependency_statuses = self.inspect_dependency_statuses(&metadata, cache_root);
        if let Some(bad) = dependency_statuses.iter().find(|s| s.status != DependencyStatus::Ok) {
            let reason = match bad.status {
                DependencyStatus::Ok => unreachable!(),
                DependencyStatus::Missing => DependencyMissReason::InterfaceMissing,
                DependencyStatus::Stale => DependencyMissReason::InterfaceFingerprintChanged,
            };
            return Err(NativeModuleCacheLoadError::DependencyFingerprintMismatch {
                module_name: bad.module_name.clone(),
                source_path: bad.source_path.clone(),
                reason,
            });
        }
        Ok(object_path)
    }

    pub fn inspect(
        &self,
        source_path: &Path,
        cache_key: &[u8; 32],
        cache_root: &Path,
    ) -> Result<NativeModuleArtifactInfo, NativeModuleCacheLoadError> {
        let metadata_path = self.metadata_path(source_path, cache_key);
        let object_path = self.object_path(source_path, cache_key);
        if !metadata_path.exists() || !object_path.exists() {
            return Err(NativeModuleCacheLoadError::NotFound);
        }
        let metadata: NativeModuleArtifactMetadata = serde_json::from_slice(
            &fs::read(&metadata_path).map_err(|_| NativeModuleCacheLoadError::InvalidMetadata)?,
        )
        .map_err(|_| NativeModuleCacheLoadError::InvalidMetadata)?;
        let dependency_statuses = self.inspect_dependency_statuses(&metadata, cache_root);
        Ok(NativeModuleArtifactInfo { object_path, metadata_path, metadata, dependency_statuses })
    }

    fn inspect_dependency_statuses(
        &self,
        metadata: &NativeModuleArtifactMetadata,
        cache_root: &Path,
    ) -> Vec<DependencyFingerprintStatus> {
        metadata
            .dependency_fingerprints
            .iter()
            .map(|dependency| {
                let dependency_path = PathBuf::from(&dependency.source_path);
                match crate::compiler::module_interface::load_cached_interface(
                    cache_root,
                    &dependency_path,
                ) {
                    Ok(current)
                        if current.interface_fingerprint == dependency.interface_fingerprint =>
                    {
                        DependencyFingerprintStatus {
                            module_name: dependency.module_name.clone(),
                            source_path: dependency.source_path.clone(),
                            expected_fingerprint: dependency.interface_fingerprint.clone(),
                            current_fingerprint: Some(current.interface_fingerprint),
                            status: DependencyStatus::Ok,
                        }
                    }
                    Ok(current) => DependencyFingerprintStatus {
                        module_name: dependency.module_name.clone(),
                        source_path: dependency.source_path.clone(),
                        expected_fingerprint: dependency.interface_fingerprint.clone(),
                        current_fingerprint: Some(current.interface_fingerprint),
                        status: DependencyStatus::Stale,
                    },
                    Err(_) => DependencyFingerprintStatus {
                        module_name: dependency.module_name.clone(),
                        source_path: dependency.source_path.clone(),
                        expected_fingerprint: dependency.interface_fingerprint.clone(),
                        current_fingerprint: None,
                        status: DependencyStatus::Missing,
                    },
                }
            })
            .collect()
    }
}

fn object_ext() -> &'static str {
    if cfg!(windows) { "obj" } else { "o" }
}

/// The cached support object for this compiler build and optimization level.
pub fn support_object_path(cache_layout: &cache_paths::CacheLayout, optimize: bool) -> PathBuf {
    // @KI-197: the compiler emits this object and the file is reused whenever
    // it exists, so the build id in its name is the only key that reaches it.
    let build = hex::encode(&hash_bytes(cache_paths::compiler_build_id().as_bytes()));
    let level = if optimize { "O2" } else { "O0" };
    cache_layout.native_dir().join(format!(
        "flux_support_{level}-{}.{}",
        &build[..16],
        object_ext()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytecode::bytecode_cache::hash_bytes;
    use crate::types::module_interface::{DependencyFingerprint, ModuleInterface};

    #[test]
    fn native_module_cache_roundtrips_metadata_validation() {
        let temp = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-scratch")
            .join(format!("flux-native-cache-{}", std::process::id()));
        let cache = NativeModuleCache::new(temp.join("native"));
        let cache_root = temp.join("root");
        fs::create_dir_all(cache_root.join("interfaces")).expect("cache root");
        let source = Path::new("examples/aoc/2024/Day06Solver.flx");
        let dep_path = Path::new("lib/Flow/List.flx");
        let dep_interface_path =
            crate::compiler::module_interface::interface_path(&cache_root, dep_path);
        let mut dep_interface = ModuleInterface::new("Flow.List", "deadbeef", "config");
        dep_interface.interface_fingerprint = "feedface".to_string();
        crate::compiler::module_interface::save_interface(&dep_interface_path, &dep_interface)
            .expect("save interface");
        let cache_key = hash_bytes(b"native");
        let object_path = cache
            .store(
                source,
                &cache_key,
                vec![DependencyFingerprint {
                    module_name: "Flow.List".to_string(),
                    source_path: dep_path.to_string_lossy().to_string(),
                    interface_fingerprint: dep_interface.interface_fingerprint.clone(),
                    types_fingerprint: String::new(),
                }],
                false,
            )
            .expect("store metadata");
        fs::write(&object_path, []).expect("write object");

        let validated = cache.validate(source, &cache_key, &cache_root).expect("validate artifact");
        assert_eq!(validated, object_path);
    }

    #[test]
    fn native_module_cache_inspect_reports_stale_dependency() {
        let temp = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-scratch")
            .join(format!("flux-native-cache-stale-{}", std::process::id()));
        let cache = NativeModuleCache::new(temp.join("native"));
        let cache_root = temp.join("root");
        fs::create_dir_all(cache_root.join("interfaces")).expect("cache root");
        let source = Path::new("examples/aoc/2024/Day06Solver.flx");
        let dep_path = Path::new("lib/Flow/List.flx");
        let dep_interface_path =
            crate::compiler::module_interface::interface_path(&cache_root, dep_path);
        let mut dep_interface = ModuleInterface::new("Flow.List", "deadbeef", "config");
        dep_interface.interface_fingerprint = "feedface".to_string();
        crate::compiler::module_interface::save_interface(&dep_interface_path, &dep_interface)
            .expect("save interface");
        let cache_key = hash_bytes(b"native-stale");
        let object_path = cache
            .store(
                source,
                &cache_key,
                vec![DependencyFingerprint {
                    module_name: "Flow.List".to_string(),
                    source_path: dep_path.to_string_lossy().to_string(),
                    interface_fingerprint: "expected".to_string(),
                    types_fingerprint: String::new(),
                }],
                false,
            )
            .expect("store metadata");
        fs::write(&object_path, []).expect("write object");

        let info = cache.inspect(source, &cache_key, &cache_root).expect("inspect artifact");
        assert_eq!(info.dependency_statuses.len(), 1);
        assert_eq!(info.dependency_statuses[0].status, DependencyStatus::Stale);
        assert_eq!(info.dependency_statuses[0].current_fingerprint.as_deref(), Some("feedface"));
    }
}
