use std::{
    fs::{self, File},
    hash::{DefaultHasher, Hasher},
    io::{Read, Write},
    path::{Path, PathBuf},
};

use crate::{
    bytecode::{
        bytecode_cache::cache_serialization::{
            read_function_debug_info_naming, read_object_naming, read_string, read_u32,
            write_function_debug_info_naming, write_object_naming, write_string, write_u16,
            write_u32,
        },
        bytecode_cache::cache_validation::{
            validate_cache_key, validate_format_version, validate_magic,
        },
        debug_info::FunctionDebugInfo,
    },
    compiler::module_interface,
    diagnostics::position::Span,
    runtime::value::Value,
    shared::{cache_paths, hex},
    types::module_interface::DependencyMissReason,
};

const MAGIC: &[u8; 4] = b"FXMC";
const FORMAT_VERSION: u16 = crate::shared::cache_paths::CACHE_FORMAT;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModuleCacheLoadError {
    NotFound,
    BadMagic,
    FormatVersionMismatch,
    CompilerVersionMismatch,
    CacheKeyMismatch,
    DependencyFingerprintMismatch { path: String, reason: DependencyMissReason },
    CorruptPayload,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleCacheInspectInfo {
    pub cache_path: PathBuf,
    pub compiler_version: String,
    pub format_version: u16,
    pub cache_key: String,
    pub dependency_statuses: Vec<ModuleCacheDependencyStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleCacheDependencyStatus {
    pub source_path: String,
    pub expected_fingerprint: String,
    pub current_fingerprint: Option<String>,
    pub status: ModuleDependencyStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleDependencyStatus {
    Ok,
    Missing,
    Stale,
}

impl ModuleCacheLoadError {
    pub fn message(&self) -> String {
        match self {
            Self::NotFound => "not found".to_string(),
            Self::BadMagic => "bad magic".to_string(),
            Self::FormatVersionMismatch => "format version mismatch".to_string(),
            Self::CompilerVersionMismatch => "compiler version mismatch".to_string(),
            Self::CacheKeyMismatch => "cache key mismatch".to_string(),
            Self::DependencyFingerprintMismatch { path, reason } => {
                format!("dependency mismatch ({path}): {}", reason.label())
            }
            Self::CorruptPayload => "corrupt payload".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CachedModuleBinding {
    pub name: String,
    pub index: usize,
    pub span: Span,
    pub is_assigned: bool,
    pub kind: CachedModuleBindingKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CachedModuleBindingKind {
    Defined = 0,
    Imported = 1,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CachedModuleBytecode {
    pub globals: Vec<CachedModuleBinding>,
    pub constants: Vec<Value>,
    pub instructions: Vec<u8>,
    pub debug_info: FunctionDebugInfo,
}

pub struct ModuleBytecodeCache {
    dir: PathBuf,
}

impl ModuleBytecodeCache {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn load(
        &self,
        source_path: &Path,
        cache_key: &[u8; 32],
        compiler_version: &str,
        interfaces_dir: &Path,
    ) -> Option<CachedModuleBytecode> {
        self.load_with_reason(source_path, cache_key, compiler_version, interfaces_dir).ok()
    }

    pub fn load_failure_reason(
        &self,
        source_path: &Path,
        cache_key: &[u8; 32],
        compiler_version: &str,
        interfaces_dir: &Path,
    ) -> Option<String> {
        self.load_with_reason(source_path, cache_key, compiler_version, interfaces_dir)
            .err()
            .map(|err| err.message())
    }

    fn load_with_reason(
        &self,
        source_path: &Path,
        cache_key: &[u8; 32],
        compiler_version: &str,
        interfaces_dir: &Path,
    ) -> Result<CachedModuleBytecode, ModuleCacheLoadError> {
        let _timer = crate::shared::pass_times::start("load bytecode");
        let path = self.cache_path(source_path, cache_key);
        let file = File::open(path).map_err(|_| ModuleCacheLoadError::NotFound)?;
        read_module(file, source_path, cache_key, compiler_version, |deps| {
            validate_interface_deps(deps, interfaces_dir)
        })
        .map(|(module, _)| module)
    }

    /// Loads a module without looking at the interfaces it depends on. The
    /// second value is those, as `(source path, interface fingerprint)`: the
    /// module may be used only if each is still the same.
    pub fn load_with_unchecked_deps(
        &self,
        source_path: &Path,
        cache_key: &[u8; 32],
        compiler_version: &str,
    ) -> Option<(CachedModuleBytecode, Vec<(String, String)>)> {
        let _timer = crate::shared::pass_times::start("load bytecode");
        let file = File::open(self.cache_path(source_path, cache_key)).ok()?;
        read_module(file, source_path, cache_key, compiler_version, |_| Ok(())).ok()
    }

    pub fn store(
        &self,
        source_path: &Path,
        cache_key: &[u8; 32],
        compiler_version: &str,
        bytecode: &CachedModuleBytecode,
        deps: &[(String, String)],
    ) -> std::io::Result<()> {
        let _timer = crate::shared::pass_times::start("store bytecode");
        fs::create_dir_all(&self.dir)?;
        let path = self.cache_path(source_path, cache_key);
        let tmp_path = path.with_extension(format!(
            "{}.tmp",
            path.extension().and_then(|ext| ext.to_str()).unwrap_or("fxm")
        ));
        let mut file = File::create(&tmp_path)?;
        write_module(&mut file, source_path, cache_key, compiler_version, bytecode, deps)?;
        drop(file);
        // Not flushed to the disk first, which would slow a first compile by
        // 12 to 33%. A file that a power cut damages fails its checksum, so
        // the module is compiled again.
        fs::rename(tmp_path, path)?;

        Ok(())
    }

    pub fn cache_path(&self, source_path: &Path, cache_key: &[u8; 32]) -> PathBuf {
        self.dir.join(cache_paths::cache_key_filename(source_path, cache_key, "fxm"))
    }

    pub fn inspect(
        &self,
        source_path: &Path,
        cache_key: &[u8; 32],
        compiler_version: &str,
        interfaces_dir: &Path,
    ) -> Result<ModuleCacheInspectInfo, ModuleCacheLoadError> {
        let path = self.cache_path(source_path, cache_key);
        let bytes = fs::read(&path).map_err(|_| ModuleCacheLoadError::NotFound)?;
        let mut reader = bytes.as_slice();

        validate_magic(&mut reader, MAGIC).ok_or(ModuleCacheLoadError::BadMagic)?;
        validate_format_version(&mut reader, FORMAT_VERSION)
            .ok_or(ModuleCacheLoadError::FormatVersionMismatch)?;

        let cached_compiler_version =
            read_string(&mut reader).ok_or(ModuleCacheLoadError::CorruptPayload)?;
        if cached_compiler_version != compiler_version {
            return Err(ModuleCacheLoadError::CompilerVersionMismatch);
        }
        if !is_intact(&bytes) {
            return Err(ModuleCacheLoadError::CorruptPayload);
        }

        validate_cache_key(&mut reader, cache_key).ok_or(ModuleCacheLoadError::CacheKeyMismatch)?;

        let deps_count =
            read_u32(&mut reader).ok_or(ModuleCacheLoadError::CorruptPayload)? as usize;
        let dependency_statuses = read_interface_deps(&mut reader, deps_count)?
            .into_iter()
            .map(|(dep_path, expected_fingerprint)| {
                let dep_source_path = Path::new(&dep_path);
                match module_interface::load_cached_interface(interfaces_dir, dep_source_path) {
                    Ok(interface) if interface.interface_fingerprint == expected_fingerprint => {
                        ModuleCacheDependencyStatus {
                            source_path: dep_path,
                            expected_fingerprint,
                            current_fingerprint: Some(interface.interface_fingerprint),
                            status: ModuleDependencyStatus::Ok,
                        }
                    }
                    Ok(interface) => ModuleCacheDependencyStatus {
                        source_path: dep_path,
                        expected_fingerprint,
                        current_fingerprint: Some(interface.interface_fingerprint),
                        status: ModuleDependencyStatus::Stale,
                    },
                    Err(_) => ModuleCacheDependencyStatus {
                        source_path: dep_path,
                        expected_fingerprint,
                        current_fingerprint: None,
                        status: ModuleDependencyStatus::Missing,
                    },
                }
            })
            .collect();

        Ok(ModuleCacheInspectInfo {
            cache_path: path,
            compiler_version: cached_compiler_version,
            format_version: FORMAT_VERSION,
            cache_key: hex::encode(cache_key),
            dependency_statuses,
        })
    }
}

/// The last bytes of a stored module: a hash of all the bytes before them.
///
/// The hash may differ between Rust releases, which is fine because a module
/// is only read by the compiler build that wrote it.
fn checksum(contents: &[u8]) -> [u8; 8] {
    let mut hasher = DefaultHasher::new();
    hasher.write(contents);
    hasher.finish().to_le_bytes()
}

/// Whether a stored module still has the bytes that were written. Damaged
/// ones can decode into other instructions, so this comes before decoding.
pub(crate) fn is_intact(stored: &[u8]) -> bool {
    stored.split_last_chunk().is_some_and(|(contents, sum)| checksum(contents) == *sum)
}

/// Decodes the module `store` saved and the interfaces it depends on, or says
/// why it can't be used. `check_deps` sees those before the rest is decoded.
fn read_module(
    mut source: impl Read,
    source_path: &Path,
    cache_key: &[u8; 32],
    compiler_version: &str,
    check_deps: impl FnOnce(&[(String, String)]) -> Result<(), ModuleCacheLoadError>,
) -> Result<(CachedModuleBytecode, Vec<(String, String)>), ModuleCacheLoadError> {
    // @KI-381: decode from memory, because each read from a file is a system call.
    let mut bytes = Vec::new();
    source.read_to_end(&mut bytes).map_err(|_| ModuleCacheLoadError::CorruptPayload)?;
    let mut reader = bytes.as_slice();
    let own_file = source_path.to_string_lossy();

    validate_magic(&mut reader, MAGIC).ok_or(ModuleCacheLoadError::BadMagic)?;
    validate_format_version(&mut reader, FORMAT_VERSION)
        .ok_or(ModuleCacheLoadError::FormatVersionMismatch)?;

    let cached_compiler_version =
        read_string(&mut reader).ok_or(ModuleCacheLoadError::CorruptPayload)?;
    if cached_compiler_version != compiler_version {
        return Err(ModuleCacheLoadError::CompilerVersionMismatch);
    }
    if !is_intact(&bytes) {
        return Err(ModuleCacheLoadError::CorruptPayload);
    }

    validate_cache_key(&mut reader, cache_key).ok_or(ModuleCacheLoadError::CacheKeyMismatch)?;

    let deps_count = read_u32(&mut reader).ok_or(ModuleCacheLoadError::CorruptPayload)? as usize;
    let deps = read_interface_deps(&mut reader, deps_count)?;
    check_deps(&deps)?;

    let globals_count = read_u32(&mut reader).ok_or(ModuleCacheLoadError::CorruptPayload)? as usize;
    let mut globals = Vec::with_capacity(globals_count);
    for _ in 0..globals_count {
        globals.push(read_binding(&mut reader).ok_or(ModuleCacheLoadError::CorruptPayload)?);
    }

    let constants_count =
        read_u32(&mut reader).ok_or(ModuleCacheLoadError::CorruptPayload)? as usize;
    let mut constants = Vec::with_capacity(constants_count);
    for _ in 0..constants_count {
        constants.push(
            read_object_naming(&mut reader, Some(&own_file))
                .ok_or(ModuleCacheLoadError::CorruptPayload)?,
        );
    }

    let instructions_len =
        read_u32(&mut reader).ok_or(ModuleCacheLoadError::CorruptPayload)? as usize;
    let mut instructions = vec![0u8; instructions_len];
    reader.read_exact(&mut instructions).map_err(|_| ModuleCacheLoadError::CorruptPayload)?;

    let debug_info = read_function_debug_info_naming(&mut reader, Some(&own_file))
        .ok_or(ModuleCacheLoadError::CorruptPayload)?;

    Ok((CachedModuleBytecode { globals, constants, instructions, debug_info }, deps))
}

fn write_module(
    mut sink: impl Write,
    source_path: &Path,
    cache_key: &[u8; 32],
    compiler_version: &str,
    bytecode: &CachedModuleBytecode,
    deps: &[(String, String)],
) -> std::io::Result<()> {
    // @KI-381: encode in memory and write once, because each write is a system call.
    let mut writer = Vec::new();
    writer.write_all(MAGIC)?;
    write_u16(&mut writer, FORMAT_VERSION)?;
    write_string(&mut writer, compiler_version)?;
    writer.write_all(cache_key)?;

    write_u32(&mut writer, deps.len() as u32)?;
    for (dep_path, dep_fingerprint) in deps {
        write_string(&mut writer, dep_path)?;
        write_string(&mut writer, dep_fingerprint)?;
    }

    write_u32(&mut writer, bytecode.globals.len() as u32)?;
    for binding in &bytecode.globals {
        write_binding(&mut writer, binding)?;
    }

    let own_file = source_path.to_string_lossy();
    write_u32(&mut writer, bytecode.constants.len() as u32)?;
    for constant in &bytecode.constants {
        write_object_naming(&mut writer, constant, Some(&own_file))?;
    }

    write_u32(&mut writer, bytecode.instructions.len() as u32)?;
    writer.write_all(&bytecode.instructions)?;
    write_function_debug_info_naming(&mut writer, Some(&bytecode.debug_info), Some(&own_file))?;
    let sum = checksum(&writer);
    writer.extend_from_slice(&sum);
    sink.write_all(&writer)
}

fn validate_interface_deps(
    deps: &[(String, String)],
    interfaces_dir: &Path,
) -> Result<(), ModuleCacheLoadError> {
    for (dep_path, expected_fingerprint) in deps {
        let dep_source_path = Path::new(dep_path);
        let interface = module_interface::load_cached_interface(interfaces_dir, dep_source_path)
            .map_err(|_| ModuleCacheLoadError::DependencyFingerprintMismatch {
                path: dep_path.clone(),
                reason: DependencyMissReason::InterfaceMissing,
            })?;
        if interface.interface_fingerprint != *expected_fingerprint {
            return Err(ModuleCacheLoadError::DependencyFingerprintMismatch {
                path: dep_path.clone(),
                reason: DependencyMissReason::InterfaceFingerprintChanged,
            });
        }
    }
    Ok(())
}

fn read_interface_deps(
    reader: &mut impl Read,
    deps_count: usize,
) -> Result<Vec<(String, String)>, ModuleCacheLoadError> {
    let mut deps = Vec::with_capacity(deps_count);
    for _ in 0..deps_count {
        let dep_path = read_string(reader).ok_or(ModuleCacheLoadError::CorruptPayload)?;
        let expected_fingerprint =
            read_string(reader).ok_or(ModuleCacheLoadError::CorruptPayload)?;
        deps.push((dep_path, expected_fingerprint));
    }
    Ok(deps)
}

fn write_binding(writer: &mut impl Write, binding: &CachedModuleBinding) -> std::io::Result<()> {
    write_string(writer, &binding.name)?;
    write_u32(writer, binding.index as u32)?;
    write_u32(writer, binding.span.start.line as u32)?;
    write_u32(writer, binding.span.start.column as u32)?;
    write_u32(writer, binding.span.end.line as u32)?;
    write_u32(writer, binding.span.end.column as u32)?;
    writer.write_all(&[u8::from(binding.is_assigned)])?;
    writer.write_all(&[binding.kind as u8])?;
    Ok(())
}

fn read_binding(reader: &mut impl Read) -> Option<CachedModuleBinding> {
    let name = read_string(reader)?;
    let index = read_u32(reader)? as usize;
    let start_line = read_u32(reader)? as usize;
    let start_col = read_u32(reader)? as usize;
    let end_line = read_u32(reader)? as usize;
    let end_col = read_u32(reader)? as usize;
    let mut assigned = [0u8; 1];
    reader.read_exact(&mut assigned).ok()?;
    let mut kind = [0u8; 1];
    reader.read_exact(&mut kind).ok()?;

    Some(CachedModuleBinding {
        name,
        index,
        span: Span::new(
            crate::diagnostics::position::Position::new(start_line, start_col),
            crate::diagnostics::position::Position::new(end_line, end_col),
        ),
        is_assigned: assigned[0] != 0,
        kind: match kind[0] {
            0 => CachedModuleBindingKind::Defined,
            1 => CachedModuleBindingKind::Imported,
            _ => return None,
        },
    })
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        path::{Path, PathBuf},
    };

    use crate::{
        bytecode::{
            bytecode_cache::{hash_bytes, hash_cache_key},
            debug_info::{EffectSummary, FunctionDebugInfo, InstructionLocation, Location},
        },
        compiler::module_interface,
        diagnostics::position::{Position, Span},
        runtime::{
            handler_descriptor::HandlerDescriptor, perform_descriptor::PerformDescriptor,
            value::Value,
        },
        syntax::Identifier,
        types::module_interface::ModuleInterface,
    };

    use super::{
        CachedModuleBinding, CachedModuleBindingKind, CachedModuleBytecode, ModuleBytecodeCache,
        ModuleCacheLoadError, ModuleDependencyStatus, read_module, write_module,
    };

    fn temp_dir(name: &str) -> PathBuf {
        let mut path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("test-scratch");
        let nanos =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let pid = std::process::id();
        path.push(format!("flux_module_cache_{}_{}_{}", name, pid, nanos));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn module_cache_roundtrips_module_bytecode() {
        let dir = temp_dir("roundtrip");
        let cache = ModuleBytecodeCache::new(&dir);
        let source_path = PathBuf::from("Example.flx");
        let source_hash = hash_bytes(b"module Example {}");
        let config_hash = hash_bytes(b"strict=0");
        let cache_key = hash_cache_key(&source_hash, &config_hash);
        let payload = CachedModuleBytecode {
            globals: vec![CachedModuleBinding {
                name: "Example.answer".to_string(),
                index: 3,
                span: Span::new(Position::new(1, 0), Position::new(1, 6)),
                is_assigned: true,
                kind: CachedModuleBindingKind::Defined,
            }],
            constants: vec![Value::Integer(42)],
            instructions: vec![1, 2, 3, 4],
            debug_info: FunctionDebugInfo::new(
                None,
                vec!["Example.flx".to_string()],
                vec![InstructionLocation {
                    offset: 0,
                    location: Some(Location {
                        file_id: 0,
                        span: Span::new(Position::new(1, 0), Position::new(1, 6)),
                    }),
                }],
            )
            .with_effect_summary(EffectSummary::Unknown),
        };

        cache
            .store(
                &source_path,
                &cache_key,
                crate::shared::cache_paths::compiler_build_id(),
                &payload,
                &[],
            )
            .unwrap();

        let loaded = cache
            .load(&source_path, &cache_key, crate::shared::cache_paths::compiler_build_id(), &dir)
            .expect("expected module cache hit");

        assert_eq!(loaded, payload);

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn inspect_reports_stale_dependency_interface() {
        let cache_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-scratch")
            .join(format!("flux_module_cache_inspect_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&cache_root);
        std::fs::create_dir_all(&cache_root).expect("cache root");
        let cache_dir = cache_root.join("vm");
        let cache = ModuleBytecodeCache::new(cache_dir);
        let source_path = Path::new("examples/aoc/2024/Day06Solver.flx");
        let cache_key = crate::bytecode::bytecode_cache::hash_bytes(b"cache-key");
        let dep_path = Path::new("lib/Flow/List.flx");
        let interface_path = module_interface::interface_path(&cache_root, dep_path);
        std::fs::create_dir_all(interface_path.parent().expect("parent")).expect("mkdirs");
        let mut interface =
            crate::types::module_interface::ModuleInterface::new("Flow.List", "source", "config");
        interface.interface_fingerprint = "actual-fingerprint".to_string();
        module_interface::save_interface(&interface_path, &interface).expect("save interface");

        let bytecode = CachedModuleBytecode {
            globals: Vec::new(),
            constants: Vec::new(),
            instructions: Vec::new(),
            debug_info: FunctionDebugInfo::default(),
        };
        cache
            .store(
                source_path,
                &cache_key,
                crate::shared::cache_paths::compiler_build_id(),
                &bytecode,
                &[(dep_path.to_string_lossy().to_string(), "expected-fingerprint".to_string())],
            )
            .expect("store");

        let info = cache
            .inspect(
                source_path,
                &cache_key,
                crate::shared::cache_paths::compiler_build_id(),
                &cache_root,
            )
            .expect("inspect");
        assert_eq!(info.dependency_statuses.len(), 1);
        assert_eq!(info.dependency_statuses[0].status, ModuleDependencyStatus::Stale);
    }

    #[test]
    fn module_cache_invalidates_on_dependency_interface_fingerprint_change() {
        let dir = temp_dir("dep_fingerprint");
        let cache = ModuleBytecodeCache::new(&dir);
        let source_path = PathBuf::from("Example.flx");
        let dep_source = PathBuf::from("Dep.flx");
        let source_hash = hash_bytes(b"module Example {}");
        let config_hash = hash_bytes(b"strict=0");
        let cache_key = hash_cache_key(&source_hash, &config_hash);
        let payload = CachedModuleBytecode {
            globals: vec![],
            constants: vec![],
            instructions: vec![1, 2, 3],
            debug_info: FunctionDebugInfo::new(None, vec![], vec![])
                .with_effect_summary(EffectSummary::Unknown),
        };

        let mut dep_interface = ModuleInterface::new("Dep", "source", "config");
        dep_interface.interface_fingerprint = "current-abi".to_string();
        let dep_interface_path = module_interface::interface_path(&dir, &dep_source);
        module_interface::save_interface(&dep_interface_path, &dep_interface).unwrap();

        cache
            .store(
                &source_path,
                &cache_key,
                crate::shared::cache_paths::compiler_build_id(),
                &payload,
                &[(dep_source.to_string_lossy().to_string(), "stale-abi".to_string())],
            )
            .unwrap();

        let loaded = cache.load(
            &source_path,
            &cache_key,
            crate::shared::cache_paths::compiler_build_id(),
            &dir,
        );
        assert!(loaded.is_none());

        let reason = cache
            .load_failure_reason(
                &source_path,
                &cache_key,
                crate::shared::cache_paths::compiler_build_id(),
                &dir,
            )
            .expect("expected cache miss reason");
        assert!(
            reason.contains("dependency mismatch"),
            "expected dependency mismatch reason, got: {reason}"
        );

        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn module_cache_roundtrips_effect_descriptor_constants() {
        let dir = temp_dir("effect_descriptors");
        let cache = ModuleBytecodeCache::new(&dir);
        let source_path = PathBuf::from("Effects.flx");
        let source_hash = hash_bytes(b"module Effects {}");
        let config_hash = hash_bytes(b"strict=0");
        let cache_key = hash_cache_key(&source_hash, &config_hash);
        let payload = CachedModuleBytecode {
            globals: vec![],
            constants: vec![
                Value::HandlerDescriptor(std::rc::Rc::new(HandlerDescriptor {
                    effect: Identifier::new(10),
                    effect_name: "Console".into(),
                    ops: vec![Identifier::new(11), Identifier::new(12)],
                    op_names: vec!["print".into(), "flush".into()],
                    has_state: false,
                    is_discard: true,
                    kind: crate::aether::tail_resumptive::HandleKind::Captured,
                })),
                Value::PerformDescriptor(std::rc::Rc::new(PerformDescriptor {
                    effect: Identifier::new(10),
                    op: Identifier::new(11),
                    effect_name: "Console".into(),
                    op_name: "print".into(),
                })),
            ],
            instructions: vec![1, 2, 3],
            debug_info: FunctionDebugInfo::default(),
        };

        cache
            .store(
                &source_path,
                &cache_key,
                crate::shared::cache_paths::compiler_build_id(),
                &payload,
                &[],
            )
            .expect("store");

        let loaded = cache
            .load(&source_path, &cache_key, crate::shared::cache_paths::compiler_build_id(), &dir)
            .expect("expected module cache hit");

        assert_eq!(loaded, payload);

        std::fs::remove_dir_all(dir).ok();
    }

    /// A power cut can leave zeros or old bytes in a file that was written but
    /// had not reached the disk. They must not run as instructions.
    #[test]
    fn a_damaged_module_is_not_loaded() {
        const INSTRUCTIONS: [u8; 4] = [0xa1, 0xb2, 0xc3, 0xd4];
        let dir = temp_dir("damaged");
        let cache = ModuleBytecodeCache::new(&dir);
        let source_path = PathBuf::from("Example.flx");
        let cache_key = hash_bytes(b"cache-key");
        let build = crate::shared::cache_paths::compiler_build_id();
        let payload = CachedModuleBytecode {
            globals: vec![],
            constants: vec![Value::Integer(42)],
            instructions: INSTRUCTIONS.to_vec(),
            debug_info: FunctionDebugInfo::default(),
        };
        cache.store(&source_path, &cache_key, build, &payload, &[]).expect("store");
        let path = cache.cache_path(&source_path, &cache_key);
        let good = std::fs::read(&path).expect("the stored module");
        let load = |bytes: &[u8]| {
            std::fs::write(&path, bytes).expect("damage the module");
            cache.load_with_reason(&source_path, &cache_key, build, &dir)
        };

        let instructions = good.windows(4).position(|w| w == INSTRUCTIONS).expect("instructions");
        let mut changed = good.clone();
        changed[instructions] ^= 1;
        assert_eq!(load(&changed), Err(ModuleCacheLoadError::CorruptPayload), "one changed bit");

        let mut zeroed = good.clone();
        zeroed[instructions..].fill(0);
        assert_eq!(load(&zeroed), Err(ModuleCacheLoadError::CorruptPayload), "a zeroed end");

        for at in 0..good.len() {
            let mut changed = good.clone();
            changed[at] ^= 1;
            assert!(load(&changed).is_err(), "byte {at} of {} changed", good.len());
        }
        assert_eq!(load(&good), Ok(payload));

        std::fs::remove_dir_all(dir).ok();
    }

    /// Counts the calls that would each be a system call on a file.
    struct Counting<T> {
        inner: T,
        calls: usize,
    }

    impl<T: Read> Read for Counting<T> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.calls += 1;
            self.inner.read(buf)
        }
    }

    impl<T: Write> Write for Counting<T> {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.calls += 1;
            self.inner.write(buf)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            self.inner.flush()
        }
    }

    fn module_with_many_locations() -> CachedModuleBytecode {
        let locations = (0..300)
            .map(|offset| InstructionLocation {
                offset,
                location: Some(Location {
                    file_id: 0,
                    span: Span::new(Position::new(offset + 1, 0), Position::new(offset + 1, 6)),
                }),
            })
            .collect();
        CachedModuleBytecode {
            globals: vec![],
            constants: vec![Value::Integer(42)],
            instructions: vec![1, 2, 3, 4],
            debug_info: FunctionDebugInfo::new(None, vec!["Example.flx".to_string()], locations)
                .with_effect_summary(EffectSummary::Unknown),
        }
    }

    const KEY: [u8; 32] = [7; 32];

    fn encode(module: &CachedModuleBytecode) -> Vec<u8> {
        let mut bytes = Vec::new();
        write_module(&mut bytes, Path::new("Example.flx"), &KEY, "build", module, &[]).unwrap();
        bytes
    }

    #[test]
    fn loading_a_module_takes_few_reads_ki381() {
        let module = module_with_many_locations();
        let bytes = encode(&module);
        let mut source = Counting { inner: bytes.as_slice(), calls: 0 };

        let (loaded, _) =
            read_module(&mut source, Path::new("Example.flx"), &KEY, "build", |_| Ok(()))
                .expect("the module loads");

        assert_eq!(loaded, module);
        assert!(source.calls < 32, "{} reads for {} bytes", source.calls, bytes.len());
    }

    #[test]
    fn storing_a_module_takes_one_write_ki381() {
        let module = module_with_many_locations();
        let mut sink = Counting { inner: Vec::new(), calls: 0 };

        write_module(&mut sink, Path::new("Example.flx"), &KEY, "build", &module, &[]).unwrap();

        assert_eq!(sink.calls, 1, "writes for {} bytes", sink.inner.len());
    }

    #[test]
    fn a_cut_off_module_is_a_cache_miss_ki381() {
        let bytes = encode(&module_with_many_locations());
        for len in 0..bytes.len() {
            let loaded =
                read_module(&bytes[..len], Path::new("Example.flx"), &KEY, "build", |_| Ok(()));
            assert!(loaded.is_err(), "loaded from {len} of {} bytes", bytes.len());
        }
    }
}
