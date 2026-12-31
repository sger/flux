//! DWARF for native code (proposal 0188 S5 and S6), and CodeView beside it
//! on MSVC targets (S11): the same metadata, which LLVM writes in both.
//!
//! A `-g` build gives each emitted module one compile unit and file, and
//! each Flux function a `DISubprogram`. Each instruction gets a location
//! from the LIR position it was emitted for. Code the compiler made (closure
//! prologues, reference counting, yield checks) is at line 0, which a
//! debugger steps over.
//!
//! Variables live in SSA values, which an unoptimised build keeps in
//! registers a debugger mostly cannot name. So each source variable gets a
//! stack slot of its own that only the debugger reads, described by
//! `llvm.dbg.declare`: the value is stored there when the variable is bound,
//! and a marker when a heap value is dropped, so a debugger never reads freed
//! memory.

use std::collections::HashMap;
use std::path::Path;

use crate::llvm::ir::{
    BlockDebug, CallConv, FunctionDebug, GlobalId, LlvmConst, LlvmFunction, LlvmInstr, LlvmLocal,
    LlvmOperand, LlvmType, ModuleDebug,
};

use super::tags::{CONS_TAG, LEFT_TAG, RIGHT_TAG, SOME_TAG, constructor_tag};
use super::{LirFnKind, LirFunction, LirInlineSite, LirLoc, LirVarKind};

/// What a debug slot holds before its variable is bound. `flux_lldb.py`
/// hides such a variable. The markers are even, so no tagged Int, and far
/// above any user-space address, so no pointer.
pub const UNBOUND_MARKER: i64 = 0x0DEB_0DEB_0000_0004;
/// What a debug slot holds once its value has been dropped.
pub const DROPPED_MARKER: i64 = 0x0DEB_0DEB_0000_0002;

/// What a debug build needs to know about the module being emitted.
#[derive(Debug, Clone)]
pub struct NativeDebug {
    /// The source file the module was compiled from.
    pub file: String,
    /// Whether to emit CodeView beside the DWARF: a `-g` build on MSVC,
    /// whose PDB Visual Studio and cdb read (0188 S11).
    pub codeview: bool,
    /// A build without `-g`: functions and lines only, for the program's
    /// own panic traces (0188 S10a), without variables or types.
    pub lines_only: bool,
}

/// Where each LLVM block's instructions came from: marks of (first
/// instruction, LIR location), and the terminator's location.
pub(super) type BlockLocs = (Vec<(usize, LirLoc)>, LirLoc);

pub(super) struct DebugBuilder {
    debug: ModuleDebug,
    file: u32,
    unit: u32,
    subroutine_type: u32,
    file_name: String,
    /// `!DILocation`s by line, column, scope and the call they are inlined
    /// at (0 for none).
    locations: HashMap<(u32, u32, u32, u32), u32>,
    /// The subprograms of inlined lambdas, by their place (0188 S9c).
    inlined_lambdas: HashMap<(u32, u32), u32>,
    /// The variable types, by name, made when first used.
    types: HashMap<&'static str, u32>,
    /// Whether a function calls `llvm.dbg.declare`, which the module must
    /// then declare.
    declares: bool,
    /// The symbol of the global holding this module's types, unique to the
    /// source file, and its debug information once described.
    types_symbol: String,
    types_global: Option<u32>,
    codeview: bool,
    lines_only: bool,
}

impl DebugBuilder {
    pub(super) fn new(native: &NativeDebug) -> Self {
        // Visual Studio and cdb do not resolve a source file's `\\?\` path.
        let path = crate::shared::paths::without_verbatim_prefix(&native.file);
        let path = Path::new(path.as_ref());
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir().map(|dir| dir.join(path)).unwrap_or_else(|_| path.to_path_buf())
        };
        let file_name = absolute
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| native.file.clone());
        let directory = absolute.parent().map(|dir| dir.display().to_string()).unwrap_or_default();

        let mut debug = ModuleDebug::default();
        let unit = debug.node(String::new());
        let file = debug.node(format!(
            "!DIFile(filename: \"{}\", directory: \"{}\")",
            escape(&file_name),
            escape(&directory)
        ));
        debug.nodes[unit as usize] = format!(
            "distinct !DICompileUnit(language: DW_LANG_C, file: !{file}, producer: \"flux {}\", \
             isOptimized: false, runtimeVersion: 0, emissionKind: {})",
            env!("CARGO_PKG_VERSION"),
            // Lines alone still name each function: outside Darwin, LLVM
            // drops a line-tables-only subprogram with nothing inlined into
            // it unless the unit asks for profiling debug info, and a trace
            // would then name the frame by its symbol (`flux_main`) rather
            // than `main`. A Windows .exe has no symbol table the program
            // reads, so there the unit is full and its DWARF names them.
            if native.lines_only && !cfg!(target_env = "msvc") {
                "LineTablesOnly, debugInfoForProfiling: true"
            } else {
                "FullDebug"
            }
        );
        // DWARF always: on Windows too, where the linker keeps its line table
        // in the .exe for the program's own traces, which cannot read the
        // CodeView a plain build never puts in a PDB.
        let mut flags = vec![debug.node("!{i32 7, !\"Dwarf Version\", i32 4}".to_string())];
        if native.codeview {
            flags.push(debug.node("!{i32 2, !\"CodeView\", i32 1}".to_string()));
        }
        flags.push(debug.node("!{i32 2, !\"Debug Info Version\", i32 3}".to_string()));
        let no_types = debug.node("!{}".to_string());
        let subroutine_type = debug.node(format!("!DISubroutineType(types: !{no_types})"));
        debug.named.push(("llvm.dbg.cu".to_string(), vec![unit]));
        debug.named.push(("llvm.module.flags".to_string(), flags));
        Self {
            debug,
            file,
            unit,
            subroutine_type,
            file_name,
            locations: HashMap::new(),
            inlined_lambdas: HashMap::new(),
            types: HashMap::new(),
            declares: false,
            types_symbol: format!(
                "flux_debug_types_{:016x}",
                fnv1a(&absolute.display().to_string())
            ),
            types_global: None,
            codeview: native.codeview,
            lines_only: native.lines_only,
        }
    }

    /// Describes `emitted`, the LLVM function made from `func`, whose blocks'
    /// locations are `blocks`. A function lowering gave no name to stays
    /// without debug information, like a C function built without `-g`.
    pub(super) fn add_function(
        &mut self,
        emitted: &mut LlvmFunction,
        func: &LirFunction,
        blocks: &[BlockLocs],
    ) {
        let Some(debug) = &func.debug else {
            return;
        };
        let name = match &debug.kind {
            LirFnKind::Named(name) => name.clone(),
            // A `__` name is one the debugger hides, as the VM's.
            LirFnKind::Lambda if debug.artificial => "__lambda".to_string(),
            LirFnKind::Lambda => {
                format!("<lambda {}:{}:{}>", self.file_name, debug.loc.line, debug.loc.col)
            }
            LirFnKind::Resumed { parent, after }
                if parent == super::cont_split::LAMBDA_PARENT && debug.artificial =>
            {
                format!("__lambda (resumed after {}:{})", after.line, after.col)
            }
            LirFnKind::Resumed { parent, after } if parent == super::cont_split::LAMBDA_PARENT => {
                format!(
                    "<lambda {}:{}:{}> (resumed after {}:{})",
                    self.file_name, debug.loc.line, debug.loc.col, after.line, after.col
                )
            }
            LirFnKind::Resumed { parent, after } => {
                format!("{parent} (resumed after {}:{})", after.line, after.col)
            }
        };
        // A continuation's prologue is not a line of its own: with the
        // perform's line there, a breakpoint on that line would stop again
        // each time the continuation starts, which `flux debug` does not.
        let scope_line = match &debug.kind {
            LirFnKind::Resumed { .. } => 0,
            _ => debug.loc.line,
        };
        let flags = if debug.artificial {
            "DIFlagArtificial | DIFlagPrototyped"
        } else {
            "DIFlagPrototyped"
        };
        // No `linkageName`: with one, lldb names the frame by the symbol
        // (`flux_app_square`) rather than by `name`.
        let subprogram = self.debug.node(format!(
            "distinct !DISubprogram(name: \"{}\", scope: !{file}, \
             file: !{file}, line: {}, type: !{}, scopeLine: {scope_line}, flags: {flags}, \
             spFlags: DISPFlagDefinition, unit: !{})",
            escape(&name),
            debug.loc.line,
            self.subroutine_type,
            self.unit,
            file = self.file,
        ));
        let line_zero = self.location(LirLoc::NONE, subprogram);
        let mut blocks = blocks.to_vec();
        if !self.lines_only {
            self.add_variables(emitted, func, subprogram, &mut blocks);
        }
        // The rest of the line a continuation resumes on ran with the call
        // it resumes after, to `flux debug`: it is not a place to stop
        // again, for a breakpoint on that line or a step (0188 S8b).
        // @KI-403: a plain build has its lines for panic traces alone, and a
        // trace leaves out a frame that has none.
        let resumed_line = match &debug.kind {
            LirFnKind::Resumed { after, .. } if !self.lines_only => Some(after.line),
            _ => None,
        };
        let shown = |loc: LirLoc| match resumed_line {
            Some(line) if loc.line == line => LirLoc::NONE,
            _ => loc,
        };
        let sites = &debug.inline_sites;
        let blocks = blocks
            .iter()
            .map(|(marks, term)| BlockDebug {
                marks: marks
                    .iter()
                    .map(|(from, loc)| (*from, self.place(shown(*loc), subprogram, sites)))
                    .collect(),
                term: Some(self.place(shown(*term), subprogram, sites)),
            })
            .collect();
        self.debug
            .functions
            .insert(emitted.name.0.clone(), FunctionDebug { subprogram, line_zero, blocks });
    }

    /// Gives each source variable of `func` defined in `emitted` a debug
    /// slot, and moves the blocks' marks past the instructions added.
    fn add_variables(
        &mut self,
        emitted: &mut LlvmFunction,
        func: &LirFunction,
        subprogram: u32,
        blocks: &mut [BlockLocs],
    ) {
        let Some(debug) = &func.debug else {
            return;
        };
        if debug.vars.is_empty() || emitted.blocks.is_empty() {
            return;
        }
        let defined: std::collections::HashSet<&str> = emitted
            .params
            .iter()
            .map(|param| param.0.as_str())
            .chain(
                emitted
                    .blocks
                    .iter()
                    .flat_map(|block| block.instrs.iter().filter_map(stored_result))
                    .map(|local| local.0.as_str()),
            )
            .collect();

        // Each variable defined here, its slot, and the slots of each value.
        let mut slots: HashMap<String, Vec<LlvmLocal>> = HashMap::new();
        let mut prologue = Vec::new();
        let mut declares = Vec::new();
        // The declares of variables of inlined lambdas, which need a location
        // inlined as their scope is (0188 S9c).
        let mut inlined_declares = Vec::new();
        // A raw Int is a plain number, which flux_lldb.py shows as `FluxInt`,
        // and a raw Float a double, `FluxFloat` (proposal 0210).
        let raw = crate::lir::verify::raw_words(func);
        let floats = crate::lir::verify::float_words(func);
        for (index, var) in debug.vars.iter().enumerate() {
            let value = format!("v{}", var.var.0);
            if !defined.contains(value.as_str()) {
                continue;
            }
            let param = func.params.iter().position(|param| *param == var.var);
            let ty = if var.kind == LirVarKind::Captured {
                self.word_type("FluxCaptured")
            } else if floats.contains(&var.var) {
                self.float_type()
            } else if raw.contains(&var.var) {
                self.word_type("FluxInt")
            } else {
                self.word_type("FluxValue")
            };
            let arg = match (var.kind, param) {
                (LirVarKind::Param, Some(position)) => format!("arg: {}, ", position + 1),
                _ => String::new(),
            };
            let flags = if var.name.starts_with("__") { ", flags: DIFlagArtificial" } else { "" };
            let line = if var.loc.is_none() { debug.loc.line } else { var.loc.line };
            let scope = match self.inlined_scope(var.loc, subprogram, &debug.inline_sites) {
                Some((scope, _)) => {
                    inlined_declares.push((declares.len(), var.loc));
                    scope
                }
                None => subprogram,
            };
            let variable = self.debug.node(format!(
                "!DILocalVariable(name: \"{}\", {arg}scope: !{scope}, file: !{}, \
                 line: {line}, type: !{ty}{flags})",
                escape(&var.name),
                self.file,
            ));
            let slot = LlvmLocal(format!("dbg.slot.{index}"));
            prologue.push(LlvmInstr::Alloca {
                dst: slot.clone(),
                ty: LlvmType::i64(),
                count: None,
                align: Some(8),
            });
            prologue.push(store(marker(UNBOUND_MARKER), &slot));
            declares.push(LlvmInstr::Call {
                dst: None,
                tail: false,
                call_conv: None,
                ret_ty: LlvmType::Void,
                callee: LlvmOperand::Global(GlobalId("llvm.dbg.declare".to_string())),
                args: vec![
                    (LlvmType::Metadata, LlvmOperand::Metadata(format!("ptr %{}", slot.0))),
                    (LlvmType::Metadata, LlvmOperand::Metadata(format!("!{variable}"))),
                    (LlvmType::Metadata, LlvmOperand::Metadata("!DIExpression()".to_string())),
                ],
                attrs: Vec::new(),
            });
            slots.entry(value).or_default().push(slot);
        }
        if slots.is_empty() {
            return;
        }
        self.declares = true;
        let first_declare = prologue.len();
        prologue.append(&mut declares);
        for param in &emitted.params {
            for slot in slots.get(&param.0).into_iter().flatten() {
                prologue.push(store(LlvmOperand::Local(param.clone()), slot));
            }
        }

        let mut dropped_count = 0;
        for (position, block) in emitted.blocks.iter_mut().enumerate() {
            let old = std::mem::take(&mut block.instrs);
            let mut instrs = Vec::with_capacity(old.len());
            // Where each old instruction went.
            let mut moved = Vec::with_capacity(old.len() + 1);
            if position == 0 {
                instrs.extend(prologue.iter().cloned());
            }
            let phis =
                old.iter().take_while(|instr| matches!(instr, LlvmInstr::Phi { .. })).count();
            for (index, instr) in old.into_iter().enumerate() {
                moved.push(instrs.len());
                let mut after = Vec::new();
                if let Some(local) = stored_result(&instr) {
                    for slot in slots.get(&local.0).into_iter().flatten() {
                        after.push(store(LlvmOperand::Local(local.clone()), slot));
                    }
                }
                if let Some(local) = dropped(&instr)
                    && let Some(local_slots) = slots.get(&local.0)
                {
                    let kept = LlvmLocal(format!("dbg.kept.{}", dropped_count));
                    dropped_count += 1;
                    after.extend(kept_after_drop(local, &kept));
                    for slot in local_slots {
                        after.push(store(LlvmOperand::Local(kept.clone()), slot));
                    }
                }
                instrs.push(instr);
                if index < phis {
                    // Phis come first in a block: store after the last.
                    block.instrs.extend(after);
                } else {
                    if index == phis {
                        let pending = std::mem::take(&mut block.instrs);
                        instrs.splice(instrs.len() - 1..instrs.len() - 1, pending);
                        *moved.last_mut().expect("just pushed") = instrs.len() - 1;
                    }
                    instrs.extend(after);
                }
            }
            // A block of phis only.
            instrs.append(&mut block.instrs);
            moved.push(instrs.len());
            block.instrs = instrs;
            if let Some((marks, _)) = blocks.get_mut(position) {
                for (from, _) in marks.iter_mut() {
                    *from = moved.get(*from).copied().unwrap_or(*from);
                }
            }
        }
        // Each inlined variable's declare at its own place, the prologue's
        // other instructions at line 0, as before.
        if let Some((marks, _)) = blocks.first_mut()
            && !inlined_declares.is_empty()
        {
            let mut placed = Vec::new();
            for (index, loc) in inlined_declares {
                placed.push((first_declare + index, loc));
                placed.push((first_declare + index + 1, LirLoc::NONE));
            }
            placed.append(marks);
            placed.sort_by_key(|(from, _)| *from);
            *marks = placed;
        }
    }

    /// The typedef `name` of a 64-bit word.
    /// `FluxFloat`: a typedef of an 8-byte DWARF float, so a debugger reads
    /// a raw Float's word as the double it holds.
    fn float_type(&mut self) -> u32 {
        if let Some(node) = self.types.get("FluxFloat") {
            return *node;
        }
        let double = self
            .debug
            .node("!DIBasicType(name: \"double\", size: 64, encoding: DW_ATE_float)".to_string());
        let node = self.debug.node(format!(
            "!DIDerivedType(tag: DW_TAG_typedef, name: \"FluxFloat\", file: !{}, baseType: !{double})",
            self.file
        ));
        self.types.insert("FluxFloat", node);
        node
    }

    fn word_type(&mut self, name: &'static str) -> u32 {
        if let Some(node) = self.types.get(name) {
            return *node;
        }
        let word = match self.types.get("int64_t") {
            Some(node) => *node,
            None => {
                let node = self.debug.node(
                    "!DIBasicType(name: \"int64_t\", size: 64, encoding: DW_ATE_signed)"
                        .to_string(),
                );
                self.types.insert("int64_t", node);
                node
            }
        };
        let node = self.debug.node(format!(
            "!DIDerivedType(tag: DW_TAG_typedef, name: \"{name}\", file: !{}, baseType: !{word})",
            self.file
        ));
        self.types.insert(name, node);
        node
    }

    /// Describes the constructors `program` knows, for `flux_lldb.py`:
    ///
    /// - `FluxCtor`, an enumeration naming each constructor tag;
    /// - for each constructor this module declares with fields, a structure
    ///   `FluxCtor.Name` laid out as its heap object, naming the fields; a
    ///   raw Float field (proposal 0210 S2) is a `FluxFloat`.
    ///
    /// No variable has these types, so the compile unit retains them.
    /// CodeView builds skip them: only `flux_lldb.py` reads them.
    pub(super) fn add_constructors(&mut self, program: &super::LirProgram) {
        if self.codeview || self.lines_only {
            return;
        }
        let mut tags: Vec<(i32, &str)> =
            [(SOME_TAG, "Some"), (LEFT_TAG, "Left"), (RIGHT_TAG, "Right"), (CONS_TAG, "Cons")]
                .into_iter()
                .chain(
                    program.constructors.iter().map(|name| (constructor_tag(name), name.as_str())),
                )
                .collect();
        tags.sort();
        tags.dedup_by_key(|(tag, _)| *tag);
        let enumerators: Vec<String> = tags
            .iter()
            .map(|(tag, name)| {
                let node = self
                    .debug
                    .node(format!("!DIEnumerator(name: \"{}\", value: {tag})", escape(name)));
                format!("!{node}")
            })
            .collect();
        let elements = self.debug.node(format!("!{{{}}}", enumerators.join(", ")));
        let int32 = self
            .debug
            .node("!DIBasicType(name: \"int32_t\", size: 32, encoding: DW_ATE_signed)".to_string());
        let ctor = self.debug.node(format!(
            "!DICompositeType(tag: DW_TAG_enumeration_type, name: \"FluxCtor\", file: !{}, \
             size: 32, baseType: !{int32}, elements: !{elements})",
            self.file
        ));
        let mut retained = vec![ctor];

        let value = self.word_type("FluxValue");
        let uint16 = self.debug.node(
            "!DIBasicType(name: \"uint16_t\", size: 16, encoding: DW_ATE_unsigned)".to_string(),
        );
        let mut declared: Vec<(&String, &Vec<Option<String>>)> =
            program.constructor_fields.iter().collect();
        declared.sort();
        for (name, fields) in declared {
            if fields.is_empty() {
                continue;
            }
            let mut members = vec![
                self.member("ctor_tag", ctor, 32, 0),
                self.member("count", uint16, 16, 32),
                self.member("raw", uint16, 16, 48),
            ];
            let raw = usize::from(program.constructor_raw.get(name).copied().unwrap_or(0));
            let first_raw = fields.len().saturating_sub(raw);
            for (index, field) in fields.iter().enumerate() {
                let field_name = field.clone().unwrap_or_else(|| format!("_{index}"));
                let ty = if index < first_raw { value } else { self.float_type() };
                members.push(self.member(&field_name, ty, 64, 64 + 64 * index as u64));
            }
            let elements = self.debug.node(format!(
                "!{{{}}}",
                members.iter().map(|member| format!("!{member}")).collect::<Vec<_>>().join(", ")
            ));
            retained.push(self.debug.node(format!(
                "!DICompositeType(tag: DW_TAG_structure_type, name: \"FluxCtor.{}\", \
                 file: !{}, size: {}, elements: !{elements})",
                escape(name),
                self.file,
                64 + 64 * fields.len()
            )));
        }

        // `dsymutil` keeps only what reachable code or data refers to, so a
        // global, `FluxDebugTypes`, holds every type here.
        let mut holder = Vec::new();
        for (index, ty) in retained.iter().enumerate() {
            holder.push(self.member(&format!("_{index}"), *ty, 0, 0));
        }
        let holder_elements = self.list(&holder);
        let holder = self.debug.node(format!(
            "!DICompositeType(tag: DW_TAG_structure_type, name: \"FluxDebugTypes\", \
             file: !{}, size: 8, elements: !{holder_elements})",
            self.file
        ));
        let variable = self.debug.node(format!(
            "distinct !DIGlobalVariable(name: \"{}\", scope: !{}, file: !{}, type: !{holder}, \
             isLocal: false, isDefinition: true)",
            self.types_symbol, self.unit, self.file
        ));
        let expression = self
            .debug
            .node(format!("!DIGlobalVariableExpression(var: !{variable}, expr: !DIExpression())"));
        self.types_global = Some(expression);

        let retained = self.list(&retained);
        let globals = self.list(&[expression]);
        let unit = &mut self.debug.nodes[self.unit as usize];
        if let Some(open) = unit.strip_suffix(')') {
            *unit = format!("{open}, retainedTypes: !{retained}, globals: !{globals})");
        }
    }

    /// A node listing `nodes`.
    fn list(&mut self, nodes: &[u32]) -> u32 {
        self.debug.node(format!(
            "!{{{}}}",
            nodes.iter().map(|node| format!("!{node}")).collect::<Vec<_>>().join(", ")
        ))
    }

    /// The global that keeps this module's Flux types in the debug
    /// information, once [`Self::add_constructors`] has described them.
    pub(super) fn types_global(&self) -> Option<crate::llvm::ir::LlvmGlobal> {
        let expression = self.types_global?;
        Some(crate::llvm::ir::LlvmGlobal {
            linkage: crate::llvm::ir::Linkage::External,
            name: GlobalId(self.types_symbol.clone()),
            ty: LlvmType::Integer(8),
            is_constant: true,
            thread_local: None,
            value: Some(LlvmConst::Int { bits: 8, value: 0 }),
            attrs: vec![format!(", !dbg !{expression}")],
        })
    }

    fn member(&mut self, name: &str, ty: u32, size: u64, offset: u64) -> u32 {
        self.debug.node(format!(
            "!DIDerivedType(tag: DW_TAG_member, name: \"{}\", file: !{}, baseType: !{ty}, \
             size: {size}, offset: {offset})",
            escape(name),
            self.file
        ))
    }

    /// Whether the module calls `llvm.dbg.declare`.
    /// Whether this is a `-g` build, rather than a plain build's lines.
    pub(super) fn is_full(&self) -> bool {
        !self.lines_only
    }

    pub(super) fn declares(&self) -> bool {
        self.declares
    }

    fn location(&mut self, loc: LirLoc, scope: u32) -> u32 {
        self.location_inlined(loc, scope, 0)
    }

    fn location_inlined(&mut self, loc: LirLoc, scope: u32, inlined_at: u32) -> u32 {
        let key = (loc.line, loc.col, scope, inlined_at);
        if let Some(node) = self.locations.get(&key) {
            return *node;
        }
        let inlined =
            if inlined_at == 0 { String::new() } else { format!(", inlinedAt: !{inlined_at}") };
        let node = self.debug.node(format!(
            "!DILocation(line: {}, column: {}, scope: !{scope}{inlined})",
            loc.line, loc.col
        ));
        self.locations.insert(key, node);
        node
    }

    /// The `!DILocation` of `loc` in the function `subprogram`: in the
    /// subprogram, or, inside a lambda the simplifier inlined, in the
    /// lambda's, inlined at its call (0188 S9c).
    fn place(&mut self, loc: LirLoc, subprogram: u32, sites: &[LirInlineSite]) -> u32 {
        match self.inlined_scope(loc, subprogram, sites) {
            Some((scope, call)) => self.location_inlined(loc, scope, call),
            None => self.location(loc, subprogram),
        }
    }

    /// For a location inside an inlined lambda, the lambda's subprogram and
    /// the location of the call it is inlined at.
    fn inlined_scope(
        &mut self,
        loc: LirLoc,
        subprogram: u32,
        sites: &[LirInlineSite],
    ) -> Option<(u32, u32)> {
        let site = *sites.get((loc.inlined as usize).checked_sub(1)?)?;
        let scope = self.inlined_lambda(site.lambda);
        let call = self.place(site.call, subprogram, sites);
        Some((scope, call))
    }

    /// The subprogram of a lambda that is inlined: a definition with no code
    /// of its own, which inlined locations name as their scope.
    fn inlined_lambda(&mut self, lambda: LirLoc) -> u32 {
        if let Some(node) = self.inlined_lambdas.get(&(lambda.line, lambda.col)) {
            return *node;
        }
        let name = format!("<lambda {}:{}:{}>", self.file_name, lambda.line, lambda.col);
        let node = self.debug.node(format!(
            "distinct !DISubprogram(name: \"{}\", scope: !{file}, file: !{file}, line: {}, \
             type: !{}, scopeLine: {}, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, \
             unit: !{})",
            escape(&name),
            lambda.line,
            self.subroutine_type,
            lambda.line,
            self.unit,
            file = self.file,
        ));
        self.inlined_lambdas.insert((lambda.line, lambda.col), node);
        node
    }

    pub(super) fn finish(self) -> ModuleDebug {
        self.debug
    }
}

/// The 64-bit value `instr` defines, which a debug slot can hold. A tail
/// call's result is left alone: a store between it and the `ret` would stop
/// the call being a tail call.
fn stored_result(instr: &LlvmInstr) -> Option<&LlvmLocal> {
    let i64_ty = LlvmType::i64();
    match instr {
        LlvmInstr::Load { dst, ty, .. }
        | LlvmInstr::Phi { dst, ty, .. }
        | LlvmInstr::Binary { dst, ty, .. }
            if *ty == i64_ty =>
        {
            Some(dst)
        }
        LlvmInstr::Cast { dst, to_ty, .. } if *to_ty == i64_ty => Some(dst),
        LlvmInstr::Select { dst, value_ty, .. } if *value_ty == i64_ty => Some(dst),
        LlvmInstr::Call { dst: Some(dst), ret_ty, tail: false, .. } if *ret_ty == i64_ty => {
            Some(dst)
        }
        _ => None,
    }
}

/// The value `instr` drops: after it, the value may be freed or reused.
fn dropped(instr: &LlvmInstr) -> Option<&LlvmLocal> {
    let LlvmInstr::Call { callee, args, .. } = instr else {
        return None;
    };
    let LlvmOperand::Global(GlobalId(name)) = callee else {
        return None;
    };
    if !matches!(
        name.as_str(),
        "flux_drop"
            | "flux_drop_inline"
            | "flux_drop_int"
            | "flux_drop_reuse"
            | "flux_free_shell"
            | "flux_free_shell_inline"
            // @KI-039: releases the box it reads.
            | "flux_unbox_int_move"
    ) {
        return None;
    }
    match args.first() {
        Some((_, LlvmOperand::Local(local))) => Some(local),
        _ => None,
    }
}

/// What a slot holds once `value` is dropped, computed into `kept`: the
/// value itself if it is an Int or a sentinel, which dropping leaves alone,
/// else the dropped marker, since the object may now be freed.
fn kept_after_drop(value: &LlvmLocal, kept: &LlvmLocal) -> Vec<LlvmInstr> {
    let part = |name: &str| LlvmLocal(format!("{}.{name}", kept.0));
    let value = LlvmOperand::Local(value.clone());
    vec![
        LlvmInstr::Binary {
            dst: part("tag"),
            op: crate::llvm::ir::LlvmValueKind::And,
            ty: LlvmType::i64(),
            lhs: value.clone(),
            rhs: marker(1),
        },
        LlvmInstr::Icmp {
            dst: part("int"),
            op: crate::llvm::ir::LlvmCmpOp::Ne,
            ty: LlvmType::i64(),
            lhs: LlvmOperand::Local(part("tag")),
            rhs: marker(0),
        },
        LlvmInstr::Icmp {
            dst: part("sentinel"),
            op: crate::llvm::ir::LlvmCmpOp::Ule,
            ty: LlvmType::i64(),
            lhs: value.clone(),
            rhs: marker(10),
        },
        LlvmInstr::Binary {
            dst: part("unboxed"),
            op: crate::llvm::ir::LlvmValueKind::Or,
            ty: LlvmType::i1(),
            lhs: LlvmOperand::Local(part("int")),
            rhs: LlvmOperand::Local(part("sentinel")),
        },
        LlvmInstr::Select {
            dst: kept.clone(),
            cond_ty: LlvmType::i1(),
            cond: LlvmOperand::Local(part("unboxed")),
            value_ty: LlvmType::i64(),
            then_value: value,
            else_value: marker(DROPPED_MARKER),
        },
    ]
}

fn marker(value: i64) -> LlvmOperand {
    LlvmOperand::Const(LlvmConst::Int { bits: 64, value: value as i128 })
}

fn store(value: LlvmOperand, slot: &LlvmLocal) -> LlvmInstr {
    LlvmInstr::Store {
        ty: LlvmType::i64(),
        value,
        ptr: LlvmOperand::Local(slot.clone()),
        align: Some(8),
    }
}

/// `declare void @llvm.dbg.declare(metadata, metadata, metadata)`.
pub(super) fn dbg_declare() -> crate::llvm::ir::LlvmDecl {
    crate::llvm::ir::LlvmDecl {
        linkage: crate::llvm::ir::Linkage::External,
        name: GlobalId("llvm.dbg.declare".to_string()),
        sig: crate::llvm::ir::LlvmFunctionSig {
            ret: LlvmType::Void,
            params: vec![LlvmType::Metadata; 3],
            varargs: false,
            call_conv: CallConv::Ccc,
        },
        attrs: vec!["nounwind".to_string()],
    }
}

/// A stable 64-bit hash, so a module's symbols do not change between builds.
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'"' | b'\\' => out.push_str(&format!("\\{byte:02X}")),
            0x20..=0x7e => out.push(byte as char),
            _ => out.push_str(&format!("\\{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module_flags(codeview: bool) -> Vec<String> {
        let builder = DebugBuilder::new(&NativeDebug {
            file: "app.flx".to_string(),
            codeview,
            lines_only: false,
        });
        let (_, flags) = builder
            .debug
            .named
            .iter()
            .find(|(name, _)| name == "llvm.module.flags")
            .expect("module flags");
        flags.iter().map(|node| builder.debug.nodes[*node as usize].clone()).collect()
    }

    #[test]
    fn a_codeview_build_says_so_in_its_module_flags() {
        let flags = module_flags(true);
        assert!(flags.iter().any(|flag| flag.contains("\"CodeView\"")));
        // And DWARF beside it, which the program's own traces read.
        assert!(flags.iter().any(|flag| flag.contains("Dwarf Version")));
        assert!(flags.iter().any(|flag| flag.contains("Debug Info Version")));
    }

    #[test]
    fn a_plain_build_has_lines_only() {
        let unit = |lines_only| {
            let builder = DebugBuilder::new(&NativeDebug {
                file: "app.flx".to_string(),
                codeview: false,
                lines_only,
            });
            assert_eq!(builder.is_full(), !lines_only);
            builder.debug.nodes[builder.unit as usize].clone()
        };
        let plain_kind = if cfg!(target_env = "msvc") {
            "emissionKind: FullDebug"
        } else {
            "emissionKind: LineTablesOnly"
        };
        assert!(unit(true).contains(plain_kind));
        assert!(unit(false).contains("emissionKind: FullDebug"));
    }

    #[test]
    fn a_dwarf_build_names_its_dwarf_version() {
        let flags = module_flags(false);
        assert!(flags.iter().any(|flag| flag.contains("Dwarf Version")));
        assert!(!flags.iter().any(|flag| flag.contains("CodeView")));
    }
}
