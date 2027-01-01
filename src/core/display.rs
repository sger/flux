/// Pretty-printer for Core IR.
///
/// Produces human-readable and debug-oriented representations of a
/// `CoreProgram` or individual `CoreExpr`. The output is intended for
/// debugging and for the `--dump-core` CLI flag — it is not a round-trippable
/// surface syntax.
use std::{collections::HashMap, fmt::Write as FmtWrite};

use crate::{
    syntax::{Identifier, interner::Interner},
    types::TypeVarId,
};

use super::{
    CoreAlt, CoreBinder, CoreBinderId, CoreExpr, CoreHandler, CoreLit, CorePat, CorePrimOp,
    CoreProgram, CoreTag, CoreType, CoreVarRef, FluxRep, TypeTable, rep_of,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreDisplayMode {
    Readable,
    Debug,
}

/// Pretty-print a complete `CoreProgram` to a `String` in readable mode.
pub fn display_program(program: &CoreProgram, interner: &Interner) -> String {
    display_program_readable(program, interner)
}

pub fn display_program_readable(program: &CoreProgram, interner: &Interner) -> String {
    Formatter::new(interner, CoreDisplayMode::Readable).display_program(program)
}

/// Pretty-print a program with each binder's id and type, as `x#12: Int`.
///
/// A binder without a type is `x#12: ?`. Its representation follows only
/// where the type doesn't give it: `x#12: ? @Int`.
pub fn display_program_debug(program: &CoreProgram, interner: &Interner) -> String {
    Formatter { types: Some(&program.types), ..Formatter::new(interner, CoreDisplayMode::Debug) }
        .display_program(program)
}

/// Pretty-print a single `CoreExpr` to a `String` (for tests / one-off use).
pub fn display_expr(expr: &CoreExpr, interner: &Interner) -> String {
    display_expr_readable(expr, interner)
}

pub fn display_expr_readable(expr: &CoreExpr, interner: &Interner) -> String {
    Formatter::new(interner, CoreDisplayMode::Readable).display_expr(expr)
}

/// Pretty-print a `CoreExpr` whose binders' types are in `types`, as
/// [`display_program_debug`] prints a program.
pub fn display_expr_debug(expr: &CoreExpr, types: &TypeTable, interner: &Interner) -> String {
    Formatter { types: Some(types), ..Formatter::new(interner, CoreDisplayMode::Debug) }
        .display_expr(expr)
}

struct Formatter<'a> {
    interner: &'a Interner,
    mode: CoreDisplayMode,
    /// The program's types, which debug mode prints.
    types: Option<&'a TypeTable>,
    temp_names: HashMap<CoreBinderId, usize>,
    next_temp: usize,
    /// The type variables named so far in the definition being printed.
    type_vars: TypeVarNames,
}

impl<'a> Formatter<'a> {
    fn new(interner: &'a Interner, mode: CoreDisplayMode) -> Self {
        Self {
            interner,
            mode,
            types: None,
            temp_names: HashMap::new(),
            next_temp: 0,
            type_vars: TypeVarNames::default(),
        }
    }

    fn display_program(mut self, program: &CoreProgram) -> String {
        let mut out = String::new();
        for (i, def) in program.defs.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            if matches!(self.mode, CoreDisplayMode::Readable)
                && is_readable_main_thunk(def.name, def.is_recursive, &def.expr, self.interner)
            {
                writeln!(out, "def main =").unwrap();
                if let CoreExpr::Lam { body, .. } = &def.expr {
                    self.write_expr(&mut out, body, 2);
                    out.push('\n');
                }
                continue;
            }

            let name = self.resolve_name(def.name);
            let keyword = if def.is_recursive { "letrec" } else { "def" };
            if matches!(self.mode, CoreDisplayMode::Debug) {
                self.type_vars = TypeVarNames::default();
                if let Some(ty) = &def.result_ty {
                    let ty_str = self.format_bound_type(ty);
                    writeln!(out, "{keyword} {name} : {ty_str} =").unwrap();
                } else {
                    writeln!(out, "{keyword} {name} =").unwrap();
                }
            } else {
                writeln!(out, "{keyword} {name} =").unwrap();
            }
            self.write_expr(&mut out, &def.expr, 2);
            out.push('\n');
        }
        out
    }

    fn display_expr(mut self, expr: &CoreExpr) -> String {
        let mut out = String::new();
        self.write_expr(&mut out, expr, 0);
        out
    }

    fn write_expr(&mut self, out: &mut String, expr: &CoreExpr, indent: usize) {
        match expr {
            CoreExpr::Var { var, .. } => out.push_str(&self.resolve_var(var)),
            CoreExpr::Lit(lit, _) => write_lit(out, lit),
            CoreExpr::Lam { params, body, .. } => {
                out.push('λ');
                for (i, p) in params.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&self.resolve_binder(p));
                }
                out.push('.');
                out.push('\n');
                push_indent(out, indent + 2);
                self.write_expr(out, body, indent + 2);
            }
            CoreExpr::App { func, args, .. } => {
                self.write_expr(out, func, indent);
                out.push('(');
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    self.write_expr_inline(out, a, indent);
                }
                out.push(')');
            }
            CoreExpr::Let { var, rhs, body, .. } => {
                write!(out, "let {} = ", self.resolve_binder(var)).unwrap();
                self.write_expr_inline(out, rhs, indent);
                out.push('\n');
                push_indent(out, indent);
                self.write_expr(out, body, indent);
            }
            CoreExpr::LetRec { var, rhs, body, .. } => {
                write!(out, "letrec {} = ", self.resolve_binder(var)).unwrap();
                self.write_expr_inline(out, rhs, indent);
                out.push('\n');
                push_indent(out, indent);
                self.write_expr(out, body, indent);
            }
            CoreExpr::LetRecGroup { bindings, body, .. } => {
                write!(out, "letrec {{").unwrap();
                for (var, rhs) in bindings {
                    out.push('\n');
                    push_indent(out, indent + 1);
                    write!(out, "{} = ", self.resolve_binder(var)).unwrap();
                    self.write_expr_inline(out, rhs, indent + 1);
                    out.push(';');
                }
                out.push('\n');
                push_indent(out, indent);
                out.push_str("} in");
                out.push('\n');
                push_indent(out, indent);
                self.write_expr(out, body, indent);
            }
            CoreExpr::Case { scrutinee, alts, .. } => {
                out.push_str("case ");
                self.write_expr_inline(out, scrutinee, indent);
                out.push_str(" of");
                for alt in alts {
                    out.push('\n');
                    self.write_alt(out, alt, indent + 2);
                }
            }
            CoreExpr::Con { tag, fields, .. } => {
                self.write_tag(out, tag);
                if !fields.is_empty() {
                    out.push('(');
                    for (i, f) in fields.iter().enumerate() {
                        if i > 0 {
                            out.push_str(", ");
                        }
                        self.write_expr_inline(out, f, indent);
                    }
                    out.push(')');
                }
            }
            CoreExpr::PrimOp { op, args, .. } => {
                write_primop_name(out, op, self.interner);
                out.push('(');
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    self.write_expr_inline(out, a, indent);
                }
                out.push(')');
            }
            CoreExpr::Return { value, .. } => {
                out.push_str("return ");
                self.write_expr_inline(out, value, indent);
            }
            CoreExpr::Perform { effect, operation, args, .. } => {
                write!(
                    out,
                    "perform {}.{}(",
                    self.resolve_name(*effect),
                    self.resolve_name(*operation)
                )
                .unwrap();
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    self.write_expr_inline(out, a, indent);
                }
                out.push(')');
            }
            CoreExpr::Handle { body, effect, parameter, handlers, .. } => {
                write!(out, "handle {}", self.resolve_name(*effect)).unwrap();
                if let Some(parameter) = parameter {
                    out.push('(');
                    self.write_expr_inline(out, parameter, indent);
                    out.push(')');
                }
                out.push_str(" {");
                for h in handlers {
                    out.push('\n');
                    self.write_handler(out, h, indent + 2);
                }
                out.push('\n');
                push_indent(out, indent);
                out.push_str("} with\n");
                push_indent(out, indent + 2);
                self.write_expr(out, body, indent + 2);
            }
            CoreExpr::MemberAccess { object, member, .. } => {
                self.write_expr_inline(out, object, indent);
                out.push('.');
                out.push_str(&self.resolve_name(*member));
            }
            CoreExpr::TupleField { object, index, .. } => {
                self.write_expr_inline(out, object, indent);
                write!(out, ".{index}").unwrap();
            }
            CoreExpr::TyLam { vars, expr, .. } => {
                let vars: Vec<_> = vars
                    .iter()
                    .map(|(var, _)| self.format_bound_type(&CoreType::Var(*var)))
                    .collect();
                write!(out, "Λ{}. ", vars.join(", ")).unwrap();
                self.write_expr(out, expr, indent);
            }
            CoreExpr::TyApp { expr, tys, .. } => {
                self.write_expr_inline(out, expr, indent);
                let tys: Vec<_> = tys.iter().map(|ty| self.format_bound_type(ty)).collect();
                write!(out, "@[{}]", tys.join(", ")).unwrap();
            }
            CoreExpr::Typed { expr, ty, .. } => {
                let ty = self.types.map(|types| types.get(*ty));
                let Some(ty) = ty.map(|ty| self.format_bound_type(ty)) else {
                    return self.write_expr(out, expr, indent);
                };
                out.push('(');
                self.write_expr(out, expr, indent);
                write!(out, " : {ty})").unwrap();
            }
        }
    }

    fn write_expr_inline(&mut self, out: &mut String, expr: &CoreExpr, indent: usize) {
        let needs_parens = matches!(
            expr,
            CoreExpr::Lam { .. }
                | CoreExpr::Let { .. }
                | CoreExpr::LetRec { .. }
                | CoreExpr::LetRecGroup { .. }
                | CoreExpr::Case { .. }
                | CoreExpr::Return { .. }
                | CoreExpr::Handle { .. }
        );
        if needs_parens {
            out.push('(');
            self.write_expr(out, expr, indent);
            out.push(')');
        } else {
            self.write_expr(out, expr, indent);
        }
    }

    fn write_alt(&mut self, out: &mut String, alt: &CoreAlt, indent: usize) {
        push_indent(out, indent);
        self.write_pat(out, &alt.pat);
        if let Some(guard) = &alt.guard {
            out.push_str(" if ");
            self.write_expr_inline(out, guard, indent);
        }
        out.push_str(" →\n");
        push_indent(out, indent + 2);
        self.write_expr(out, &alt.rhs, indent + 2);
    }

    fn write_handler(&mut self, out: &mut String, h: &CoreHandler, indent: usize) {
        push_indent(out, indent);
        write!(out, "{}(", self.resolve_name(h.operation)).unwrap();
        for (i, p) in h.params.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(&self.resolve_binder(p));
        }
        if let Some(state) = &h.state {
            if !h.params.is_empty() {
                out.push_str(", ");
            }
            out.push_str(&self.resolve_binder(state));
        }
        writeln!(out, "; {}) →", self.resolve_binder(&h.resume)).unwrap();
        push_indent(out, indent + 2);
        self.write_expr(out, &h.body, indent + 2);
    }

    fn write_pat(&mut self, out: &mut String, pat: &CorePat) {
        match pat {
            CorePat::Wildcard => out.push('_'),
            CorePat::Var(binder) => out.push_str(&self.resolve_binder(binder)),
            CorePat::Lit(lit) => write_lit(out, lit),
            CorePat::EmptyList => out.push_str("[]"),
            CorePat::Con { tag, fields } => {
                self.write_tag(out, tag);
                if !fields.is_empty() {
                    out.push('(');
                    for (i, f) in fields.iter().enumerate() {
                        if i > 0 {
                            out.push_str(", ");
                        }
                        self.write_pat(out, f);
                    }
                    out.push(')');
                }
            }
            CorePat::Tuple(elems) => {
                out.push('(');
                for (i, e) in elems.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    self.write_pat(out, e);
                }
                out.push(')');
            }
        }
    }

    fn resolve_name(&self, id: Identifier) -> String {
        self.interner
            .try_resolve(id)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("#{}", id.as_u32()))
    }

    fn temp_name(&mut self, binder_id: CoreBinderId) -> usize {
        if let Some(existing) = self.temp_names.get(&binder_id) {
            *existing
        } else {
            self.next_temp += 1;
            self.temp_names.insert(binder_id, self.next_temp);
            self.next_temp
        }
    }

    fn resolve_binder(&mut self, binder: &CoreBinder) -> String {
        let name = self.interner.try_resolve(binder.name);
        match self.mode {
            CoreDisplayMode::Readable => {
                if name.is_some() {
                    self.resolve_name(binder.name)
                } else {
                    format!("%t{}", self.temp_name(binder.id))
                }
            }
            CoreDisplayMode::Debug => {
                let name = match name {
                    Some(name) => format!("{name}#{}", binder.id.0),
                    None => format!("%t{}", self.temp_name(binder.id)),
                };
                format!("{name}: {}", self.binder_type(binder))
            }
        }
    }

    /// The type of something bound here. The variables the type quantifies are
    /// in scope in the bound function, so there they keep the names given here.
    fn format_bound_type(&mut self, ty: &CoreType) -> String {
        if let CoreType::Forall(vars, body) = ty {
            self.type_vars.name_bound(vars.iter().map(|(var, _)| *var), body);
        }
        format_core_type(ty, self.interner, &mut self.type_vars)
    }

    /// A binder's type, and its representation once explicit boxing has chosen
    /// another than the type gives. Nothing is known of a binder with no type,
    /// as of a type variable's value, so that one is expected to be `Tagged`.
    fn binder_type(&mut self, binder: &CoreBinder) -> String {
        let ty = binder.ty.zip(self.types).map(|(id, types)| types.get(id));
        let (ty, rep) = match ty {
            Some(ty) => (self.format_bound_type(ty), rep_of(ty)),
            None => ("?".to_string(), FluxRep::TaggedRep),
        };
        match binder.rep {
            Some(chosen) if chosen != rep => format!("{ty} @{}", rep_name(chosen)),
            _ => ty,
        }
    }

    fn resolve_var(&mut self, var: &CoreVarRef) -> String {
        match self.mode {
            CoreDisplayMode::Readable => match var.binder {
                Some(binder_id) => {
                    if self.interner.try_resolve(var.name).is_some() {
                        self.resolve_name(var.name)
                    } else {
                        format!("%t{}", self.temp_name(binder_id))
                    }
                }
                None => self.resolve_name(var.name),
            },
            CoreDisplayMode::Debug => match var.binder {
                Some(id) => match self.interner.try_resolve(var.name) {
                    Some(name) => format!("{name}#{id}", id = id.0),
                    None => format!("#{}[synthetic]#{}", var.name.as_u32(), id.0),
                },
                None => format!("{}#?[external]", self.resolve_name(var.name)),
            },
        }
    }

    fn write_tag(&self, out: &mut String, tag: &CoreTag) {
        match tag {
            CoreTag::Named(id) => out.push_str(&self.resolve_name(*id)),
            CoreTag::None => out.push_str("None"),
            CoreTag::Some => out.push_str("Some"),
            CoreTag::Left => out.push_str("Left"),
            CoreTag::Right => out.push_str("Right"),
            CoreTag::Nil => out.push_str("[]"),
            CoreTag::Cons => out.push_str("::"),
        }
    }
}

fn is_readable_main_thunk(
    name: Identifier,
    is_recursive: bool,
    expr: &CoreExpr,
    interner: &Interner,
) -> bool {
    interner.try_resolve(name) == Some("main")
        && is_recursive
        && matches!(expr, CoreExpr::Lam { params, .. } if params.is_empty())
}

fn write_lit(out: &mut String, lit: &CoreLit) {
    match lit {
        CoreLit::Int(i) => {
            write!(out, "{i}").unwrap();
        }
        CoreLit::Float(x) => {
            write!(out, "{x}").unwrap();
        }
        CoreLit::Bool(true) => out.push_str("true"),
        CoreLit::Bool(false) => out.push_str("false"),
        CoreLit::String(s) => {
            write!(out, "{s:?}").unwrap();
        }
        CoreLit::Unit => out.push_str("()"),
    }
}

fn write_primop_name(out: &mut String, op: &CorePrimOp, _interner: &Interner) {
    match op {
        CorePrimOp::Add => out.push_str("Add"),
        CorePrimOp::Sub => out.push_str("Sub"),
        CorePrimOp::Mul => out.push_str("Mul"),
        CorePrimOp::Div => out.push_str("Div"),
        CorePrimOp::Mod => out.push_str("Mod"),
        CorePrimOp::IAdd => out.push_str("IAdd"),
        CorePrimOp::ISub => out.push_str("ISub"),
        CorePrimOp::IMul => out.push_str("IMul"),
        CorePrimOp::IDiv => out.push_str("IDiv"),
        CorePrimOp::IMod => out.push_str("IMod"),
        CorePrimOp::FAdd => out.push_str("FAdd"),
        CorePrimOp::FSub => out.push_str("FSub"),
        CorePrimOp::FMul => out.push_str("FMul"),
        CorePrimOp::FDiv => out.push_str("FDiv"),
        CorePrimOp::Abs => out.push_str("Abs"),
        CorePrimOp::FSqrt => out.push_str("FSqrt"),
        CorePrimOp::FSin => out.push_str("FSin"),
        CorePrimOp::FCos => out.push_str("FCos"),
        CorePrimOp::FExp => out.push_str("FExp"),
        CorePrimOp::FLog => out.push_str("FLog"),
        CorePrimOp::FFloor => out.push_str("FFloor"),
        CorePrimOp::FCeil => out.push_str("FCeil"),
        CorePrimOp::FRound => out.push_str("FRound"),
        CorePrimOp::FTan => out.push_str("FTan"),
        CorePrimOp::FAsin => out.push_str("FAsin"),
        CorePrimOp::FAcos => out.push_str("FAcos"),
        CorePrimOp::FAtan => out.push_str("FAtan"),
        CorePrimOp::FSinh => out.push_str("FSinh"),
        CorePrimOp::FCosh => out.push_str("FCosh"),
        CorePrimOp::FTanh => out.push_str("FTanh"),
        CorePrimOp::FTruncate => out.push_str("FTruncate"),
        CorePrimOp::BitAnd => out.push_str("BitAnd"),
        CorePrimOp::BitOr => out.push_str("BitOr"),
        CorePrimOp::BitXor => out.push_str("BitXor"),
        CorePrimOp::BitShl => out.push_str("BitShl"),
        CorePrimOp::BitShr => out.push_str("BitShr"),
        CorePrimOp::Min => out.push_str("Min"),
        CorePrimOp::Max => out.push_str("Max"),
        CorePrimOp::Neg => out.push_str("Neg"),
        CorePrimOp::Not => out.push_str("Not"),
        CorePrimOp::Eq => out.push_str("Eq"),
        CorePrimOp::NEq => out.push_str("NEq"),
        CorePrimOp::Lt => out.push_str("Lt"),
        CorePrimOp::Le => out.push_str("Le"),
        CorePrimOp::Gt => out.push_str("Gt"),
        CorePrimOp::Ge => out.push_str("Ge"),
        CorePrimOp::ICmpEq => out.push_str("ICmpEq"),
        CorePrimOp::ICmpNe => out.push_str("ICmpNe"),
        CorePrimOp::ICmpLt => out.push_str("ICmpLt"),
        CorePrimOp::ICmpLe => out.push_str("ICmpLe"),
        CorePrimOp::ICmpGt => out.push_str("ICmpGt"),
        CorePrimOp::ICmpGe => out.push_str("ICmpGe"),
        CorePrimOp::FCmpEq => out.push_str("FCmpEq"),
        CorePrimOp::FCmpNe => out.push_str("FCmpNe"),
        CorePrimOp::FCmpLt => out.push_str("FCmpLt"),
        CorePrimOp::FCmpLe => out.push_str("FCmpLe"),
        CorePrimOp::FCmpGt => out.push_str("FCmpGt"),
        CorePrimOp::FCmpGe => out.push_str("FCmpGe"),
        CorePrimOp::And => out.push_str("And"),
        CorePrimOp::Or => out.push_str("Or"),
        CorePrimOp::Concat => out.push_str("Concat"),
        CorePrimOp::Interpolate => out.push_str("Interpolate"),
        CorePrimOp::MakeList => out.push_str("MakeList"),
        CorePrimOp::MakeArray => out.push_str("MakeArray"),
        CorePrimOp::MakeTuple => out.push_str("MakeTuple"),
        CorePrimOp::MakeHash => out.push_str("MakeHash"),
        CorePrimOp::Index => out.push_str("Index"),
        // Promoted primops (Proposal 0120)
        CorePrimOp::Print => out.push_str("Print"),
        CorePrimOp::Println => out.push_str("Println"),
        CorePrimOp::DebugTrace => out.push_str("DebugTrace"),
        CorePrimOp::ReadFile => out.push_str("ReadFile"),
        CorePrimOp::TryReadFile => out.push_str("TryReadFile"),
        CorePrimOp::FsExists => out.push_str("FsExists"),
        CorePrimOp::FsIsDir => out.push_str("FsIsDir"),
        CorePrimOp::FsIsFile => out.push_str("FsIsFile"),
        CorePrimOp::FsCreateDirAll => out.push_str("FsCreateDirAll"),
        CorePrimOp::FsRemoveFile => out.push_str("FsRemoveFile"),
        CorePrimOp::FsRemoveDirAll => out.push_str("FsRemoveDirAll"),
        CorePrimOp::FsWriteFile => out.push_str("FsWriteFile"),
        CorePrimOp::FsRename => out.push_str("FsRename"),
        CorePrimOp::FsListDir => out.push_str("FsListDir"),
        CorePrimOp::FsMetadata => out.push_str("FsMetadata"),
        CorePrimOp::Sha256 => out.push_str("Sha256"),
        CorePrimOp::Sha256File => out.push_str("Sha256File"),
        CorePrimOp::EnvVar => out.push_str("EnvVar"),
        CorePrimOp::EnvArgs => out.push_str("EnvArgs"),
        CorePrimOp::EnvCwd => out.push_str("EnvCwd"),
        CorePrimOp::EnvHomeDir => out.push_str("EnvHomeDir"),
        CorePrimOp::ProcRun => out.push_str("ProcRun"),
        CorePrimOp::BoxInt => out.push_str("BoxInt"),
        CorePrimOp::UnboxInt => out.push_str("UnboxInt"),
        CorePrimOp::UnboxIntMove => out.push_str("UnboxIntMove"),
        CorePrimOp::BoxFloat => out.push_str("BoxFloat"),
        CorePrimOp::UnboxFloat => out.push_str("UnboxFloat"),
        CorePrimOp::UnboxFloatMove => out.push_str("UnboxFloatMove"),
        CorePrimOp::FNeg => out.push_str("FNeg"),
        CorePrimOp::WriteFile => out.push_str("WriteFile"),
        CorePrimOp::ReadStdin => out.push_str("ReadStdin"),
        CorePrimOp::ReadLines => out.push_str("ReadLines"),
        CorePrimOp::StringLength => out.push_str("StringLength"),
        CorePrimOp::StringConcat => out.push_str("StringConcat"),
        CorePrimOp::StringSlice => out.push_str("StringSlice"),
        CorePrimOp::ToString => out.push_str("ToString"),
        CorePrimOp::Split => out.push_str("Split"),
        CorePrimOp::Trim => out.push_str("Trim"),
        CorePrimOp::Upper => out.push_str("Upper"),
        CorePrimOp::Lower => out.push_str("Lower"),
        CorePrimOp::Replace => out.push_str("Replace"),
        CorePrimOp::Substring => out.push_str("Substring"),
        CorePrimOp::ArrayLen => out.push_str("ArrayLen"),
        CorePrimOp::ArrayGet => out.push_str("ArrayGet"),
        CorePrimOp::ArrayGetOr => out.push_str("ArrayGetOr"),
        CorePrimOp::ArraySet => out.push_str("ArraySet"),
        CorePrimOp::ArrayPush => out.push_str("ArrayPush"),
        CorePrimOp::ArrayConcat => out.push_str("ArrayConcat"),
        CorePrimOp::ArraySlice => out.push_str("ArraySlice"),
        CorePrimOp::HamtGet => out.push_str("HamtGet"),
        CorePrimOp::HamtSet => out.push_str("HamtSet"),
        CorePrimOp::HamtDelete => out.push_str("HamtDelete"),
        CorePrimOp::HamtKeys => out.push_str("HamtKeys"),
        CorePrimOp::HamtValues => out.push_str("HamtValues"),
        CorePrimOp::HamtMerge => out.push_str("HamtMerge"),
        CorePrimOp::HamtSize => out.push_str("HamtSize"),
        CorePrimOp::HamtContains => out.push_str("HamtContains"),
        CorePrimOp::TypeOf => out.push_str("TypeOf"),
        CorePrimOp::IsInt => out.push_str("IsInt"),
        CorePrimOp::IsFloat => out.push_str("IsFloat"),
        CorePrimOp::IsString => out.push_str("IsString"),
        CorePrimOp::IsBool => out.push_str("IsBool"),
        CorePrimOp::IsArray => out.push_str("IsArray"),
        CorePrimOp::IsNone => out.push_str("IsNone"),
        CorePrimOp::IsSome => out.push_str("IsSome"),
        CorePrimOp::IsList => out.push_str("IsList"),
        CorePrimOp::IsMap => out.push_str("IsMap"),
        CorePrimOp::Panic => out.push_str("Panic"),
        CorePrimOp::ClockNow => out.push_str("ClockNow"),
        CorePrimOp::Time => out.push_str("Time"),
        CorePrimOp::ParseInt => out.push_str("ParseInt"),
        CorePrimOp::Len => out.push_str("Len"),
        CorePrimOp::CmpEq => out.push_str("CmpEq"),
        CorePrimOp::CmpNe => out.push_str("CmpNe"),
        CorePrimOp::Try => out.push_str("Try"),
        CorePrimOp::AssertThrows => out.push_str("AssertThrows"),
        // Effect handlers (Koka-style yield model)
        CorePrimOp::EvvGet => out.push_str("EvvGet"),
        CorePrimOp::EvvSet => out.push_str("EvvSet"),
        CorePrimOp::FreshMarker => out.push_str("FreshMarker"),
        CorePrimOp::EvvInsert => out.push_str("EvvInsert"),
        CorePrimOp::YieldTo => out.push_str("YieldTo"),
        CorePrimOp::YieldExtend => out.push_str("YieldExtend"),
        CorePrimOp::YieldPrompt => out.push_str("YieldPrompt"),
        CorePrimOp::IsYielding => out.push_str("IsYielding"),
        CorePrimOp::PerformDirect => out.push_str("PerformDirect"),
        CorePrimOp::InPlaceSetState => out.push_str("InPlaceSetState"),
        CorePrimOp::Unwrap => out.push_str("Unwrap"),
        CorePrimOp::SafeDiv => out.push_str("SafeDiv"),
        CorePrimOp::SafeMod => out.push_str("SafeMod"),
        // Concurrency (proposal 0174 D5-a)
        CorePrimOp::TaskSpawn => out.push_str("TaskSpawn"),
        CorePrimOp::TaskSpawnMove => out.push_str("TaskSpawnMove"),
        CorePrimOp::TaskSpawnScoped => out.push_str("TaskSpawnScoped"),
        CorePrimOp::TaskSpawnScopedMove => out.push_str("TaskSpawnScopedMove"),
        CorePrimOp::TaskBlockingJoin => out.push_str("TaskBlockingJoin"),
        CorePrimOp::TaskCancel => out.push_str("TaskCancel"),
        // Fiber primops (proposal 0174 Phase 1b)
        CorePrimOp::FiberSuspend => out.push_str("FiberSuspend"),
        CorePrimOp::FiberFork => out.push_str("FiberFork"),
        CorePrimOp::FiberGetContext => out.push_str("FiberGetContext"),
        CorePrimOp::FiberFail => out.push_str("FiberFail"),
        CorePrimOp::TaskAwait => out.push_str("TaskAwait"),
        CorePrimOp::FiberRunAsync => out.push_str("FiberRunAsync"),
        CorePrimOp::FiberYieldNow => out.push_str("FiberYieldNow"),
        CorePrimOp::FiberSleep => out.push_str("FiberSleep"),
        CorePrimOp::TcpConnect => out.push_str("TcpConnect"),
        CorePrimOp::TcpRead => out.push_str("TcpRead"),
        CorePrimOp::TcpWriteAll => out.push_str("TcpWriteAll"),
        CorePrimOp::TcpClose => out.push_str("TcpClose"),
        CorePrimOp::TcpListen => out.push_str("TcpListen"),
        CorePrimOp::TcpAccept => out.push_str("TcpAccept"),
        CorePrimOp::FiberBoth => out.push_str("FiberBoth"),
        CorePrimOp::FiberRace => out.push_str("FiberRace"),
        CorePrimOp::FiberTimeout => out.push_str("FiberTimeout"),
        CorePrimOp::FiberNewScope => out.push_str("FiberNewScope"),
        CorePrimOp::FiberForkScoped => out.push_str("FiberForkScoped"),
        CorePrimOp::FiberCancelScope => out.push_str("FiberCancelScope"),
        CorePrimOp::FiberCheckCancelled => out.push_str("FiberCheckCancelled"),
        CorePrimOp::FiberRunAsyncWith => out.push_str("FiberRunAsyncWith"),
        CorePrimOp::FiberFirstOf => out.push_str("FiberFirstOf"),
        CorePrimOp::FiberTry => out.push_str("FiberTry"),
        CorePrimOp::FiberCurrentWorkerCount => out.push_str("FiberCurrentWorkerCount"),
        CorePrimOp::ChanMake => out.push_str("ChanMake"),
        CorePrimOp::ChanSend => out.push_str("ChanSend"),
        CorePrimOp::ChanSendMove => out.push_str("ChanSendMove"),
        CorePrimOp::ChanRecv => out.push_str("ChanRecv"),
        CorePrimOp::ChanTrySend => out.push_str("ChanTrySend"),
        CorePrimOp::ChanTrySendMove => out.push_str("ChanTrySendMove"),
        CorePrimOp::ChanTryRecv => out.push_str("ChanTryRecv"),
        CorePrimOp::ChanClose => out.push_str("ChanClose"),
        CorePrimOp::ChanLen => out.push_str("ChanLen"),
        CorePrimOp::ChanCap => out.push_str("ChanCap"),
        CorePrimOp::ChanIsClosed => out.push_str("ChanIsClosed"),
        CorePrimOp::EventRecv => out.push_str("EventRecv"),
        CorePrimOp::EventSend => out.push_str("EventSend"),
        CorePrimOp::EventSendMove => out.push_str("EventSendMove"),
        CorePrimOp::EventAfter => out.push_str("EventAfter"),
        CorePrimOp::EventAlways => out.push_str("EventAlways"),
        CorePrimOp::EventNever => out.push_str("EventNever"),
        CorePrimOp::EventChoose => out.push_str("EventChoose"),
        CorePrimOp::EventWrap => out.push_str("EventWrap"),
        CorePrimOp::EventSync => out.push_str("EventSync"),
        CorePrimOp::EventPoll => out.push_str("EventPoll"),
        CorePrimOp::EventWait => out.push_str("EventWait"),
        CorePrimOp::HttpServeConfig => out.push_str("HttpServeConfig"),
        CorePrimOp::HttpShutdown => out.push_str("HttpShutdown"),
        CorePrimOp::HttpShutdownNow => out.push_str("HttpShutdownNow"),
        CorePrimOp::HttpParseRequest => out.push_str("HttpParseRequest"),
        CorePrimOp::HttpWriteResponse => out.push_str("HttpWriteResponse"),
        CorePrimOp::HttpRegisterConnection => out.push_str("HttpRegisterConnection"),
        CorePrimOp::HttpUnregisterConnection => out.push_str("HttpUnregisterConnection"),
        CorePrimOp::HttpActiveConnectionCount => out.push_str("HttpActiveConnectionCount"),
        CorePrimOp::HttpIsShuttingDown => out.push_str("HttpIsShuttingDown"),
        CorePrimOp::HttpServerStopped => out.push_str("HttpServerStopped"),
        CorePrimOp::HttpIsServerStopped => out.push_str("HttpIsServerStopped"),
        CorePrimOp::HttpParseUrl => out.push_str("HttpParseUrl"),
        CorePrimOp::HttpWriteRequest => out.push_str("HttpWriteRequest"),
        CorePrimOp::HttpParseResponse => out.push_str("HttpParseResponse"),
        CorePrimOp::JsonParse => out.push_str("JsonParse"),
        CorePrimOp::JsonStringify => out.push_str("JsonStringify"),
        CorePrimOp::HttpWriteChunkedHead => out.push_str("HttpWriteChunkedHead"),
        CorePrimOp::HttpWriteChunk => out.push_str("HttpWriteChunk"),
        CorePrimOp::HttpWriteChunkedEnd => out.push_str("HttpWriteChunkedEnd"),
    }
}

fn push_indent(out: &mut String, n: usize) {
    for _ in 0..n {
        out.push(' ');
    }
}

fn rep_name(rep: FluxRep) -> &'static str {
    match rep {
        FluxRep::IntRep => "Int",
        FluxRep::FloatRep => "Float",
        FluxRep::BoolRep => "Bool",
        FluxRep::BoxedRep => "Box",
        FluxRep::TaggedRep => "Tagged",
        FluxRep::UnitRep => "Unit",
    }
}

/// The names type variables are printed under, `a`, `b` and so on, in the
/// order they are first printed.
#[derive(Default)]
struct TypeVarNames {
    names: HashMap<TypeVarId, String>,
    next: usize,
}

impl TypeVarNames {
    fn name(&mut self, var: TypeVarId) -> &str {
        self.names.entry(var).or_insert_with(|| {
            let name = alpha_name(self.next);
            self.next += 1;
            name
        })
    }

    /// Names each of `vars`, which a `Forall` over `body` binds, in the order
    /// `body` mentions them. Returns them in that order, each with whether it
    /// was named here.
    fn name_bound(
        &mut self,
        vars: impl IntoIterator<Item = TypeVarId>,
        body: &CoreType,
    ) -> Vec<(TypeVarId, bool)> {
        let vars: Vec<_> = vars.into_iter().collect();
        let mut ordered = Vec::new();
        collect_core_bound_var_order(body, &vars, &mut ordered);
        for var in vars {
            if !ordered.contains(&var) {
                ordered.push(var);
            }
        }
        ordered
            .into_iter()
            .map(|var| {
                let new = !self.names.contains_key(&var);
                self.name(var);
                (var, new)
            })
            .collect()
    }
}

fn alpha_name(index: usize) -> String {
    let letter = ((index % 26) as u8 + b'a') as char;
    let suffix = index / 26;
    if suffix == 0 { letter.to_string() } else { format!("{letter}{suffix}") }
}

fn collect_core_bound_var_order(
    ty: &super::CoreType,
    bound: &[crate::types::TypeVarId],
    order: &mut Vec<crate::types::TypeVarId>,
) {
    use super::CoreType;
    match ty {
        CoreType::Var(var) => {
            if bound.contains(var) && !order.contains(var) {
                order.push(*var);
            }
        }
        CoreType::Forall(_, body) => collect_core_bound_var_order(body, bound, order),
        CoreType::List(elem) | CoreType::Array(elem) | CoreType::Option(elem) => {
            collect_core_bound_var_order(elem, bound, order)
        }
        CoreType::Either(left, right) | CoreType::Map(left, right) => {
            collect_core_bound_var_order(left, bound, order);
            collect_core_bound_var_order(right, bound, order);
        }
        CoreType::Tuple(elems) => {
            for elem in elems {
                collect_core_bound_var_order(elem, bound, order);
            }
        }
        CoreType::Function(params, row, ret) => {
            for param in params {
                collect_core_bound_var_order(param, bound, order);
            }
            collect_core_bound_var_order(ret, bound, order);
            if let Some(tail) = row.tail() {
                collect_core_bound_var_order(&CoreType::Var(tail), bound, order);
            }
        }
        CoreType::Row(row) => {
            if let Some(tail) = row.tail() {
                collect_core_bound_var_order(&CoreType::Var(tail), bound, order);
            }
        }
        CoreType::Adt(_, args) | CoreType::Dict(_, args) | CoreType::Assoc(_, _, args) => {
            for arg in args {
                collect_core_bound_var_order(arg, bound, order);
            }
        }
        CoreType::App(head, args) => {
            collect_core_bound_var_order(head, bound, order);
            for arg in args {
                collect_core_bound_var_order(arg, bound, order);
            }
        }
        CoreType::Int
        | CoreType::Float
        | CoreType::Bool
        | CoreType::String
        | CoreType::Unit
        | CoreType::Never
        | CoreType::Con(_) => {}
    }
}

/// `tys` as Flux writes them, with one name for each variable they share.
pub(crate) fn describe_types<const N: usize>(
    tys: [&CoreType; N],
    interner: &Interner,
) -> [String; N] {
    let mut vars = TypeVarNames::default();
    tys.map(|ty| format_core_type(ty, interner, &mut vars))
}

fn format_core_type(ty: &CoreType, interner: &Interner, vars: &mut TypeVarNames) -> String {
    match ty {
        CoreType::Int => "Int".to_string(),
        CoreType::Float => "Float".to_string(),
        CoreType::Bool => "Bool".to_string(),
        CoreType::String => "String".to_string(),
        CoreType::Unit => "Unit".to_string(),
        CoreType::Never => "Never".to_string(),
        CoreType::Var(var) => vars.name(*var).to_string(),
        CoreType::Forall(bound, body) => {
            let bound = vars.name_bound(bound.iter().map(|(var, _)| *var), body);
            let names: Vec<_> = bound.iter().map(|(var, _)| vars.name(*var).to_string()).collect();
            let rendered =
                format!("forall {}. {}", names.join(", "), format_core_type(body, interner, vars));
            // A variable bound here is out of scope after it.
            for (var, new) in bound {
                if new {
                    vars.names.remove(&var);
                }
            }
            rendered
        }
        CoreType::Con(tc) => format!("{tc:?}"),
        CoreType::App(head, args) => {
            let head = format_core_type(head, interner, vars);
            format!("{head}<{}>", format_core_types(args, interner, vars))
        }
        CoreType::List(elem) => format!("List<{}>", format_core_type(elem, interner, vars)),
        CoreType::Array(elem) => format!("Array<{}>", format_core_type(elem, interner, vars)),
        CoreType::Option(elem) => format!("Option<{}>", format_core_type(elem, interner, vars)),
        CoreType::Either(left, right) => {
            let left = format_core_type(left, interner, vars);
            format!("Either<{left}, {}>", format_core_type(right, interner, vars))
        }
        CoreType::Map(key, value) => {
            let key = format_core_type(key, interner, vars);
            format!("Map<{key}, {}>", format_core_type(value, interner, vars))
        }
        CoreType::Tuple(elems) => format!("({})", format_core_types(elems, interner, vars)),
        CoreType::Function(params, row, ret) => {
            let params = format_core_types(params, interner, vars);
            let row = format_row(row, interner, vars);
            format!("({params}) -> {row}{}", format_core_type(ret, interner, vars))
        }
        CoreType::Adt(name, args) => {
            let name = resolve_or(interner, *name, "Adt");
            if args.is_empty() {
                name
            } else {
                format!("{name}<{}>", format_core_types(args, interner, vars))
            }
        }
        CoreType::Dict(class, args) => {
            let name = resolve_or(interner, class.name, "Class");
            format!("Dict<{name}<{}>>", format_core_types(args, interner, vars))
        }
        CoreType::Assoc(_, name, args) => {
            let name = resolve_or(interner, *name, "Assoc");
            format!("{name}<{}>", format_core_types(args, interner, vars))
        }
        CoreType::Row(row) => match format_row(row, interner, vars) {
            row if row.is_empty() => "<>".to_string(),
            row => row.trim_end().to_string(),
        },
    }
}

fn format_core_types(tys: &[CoreType], interner: &Interner, vars: &mut TypeVarNames) -> String {
    tys.iter().map(|ty| format_core_type(ty, interner, vars)).collect::<Vec<_>>().join(", ")
}

/// A row before a function's result, `<IO, State | e> `, and nothing for the
/// closed empty row.
fn format_row(row: &super::CoreEffectRow, interner: &Interner, vars: &mut TypeVarNames) -> String {
    let labels: Vec<_> =
        row.labels().iter().map(|label| resolve_or(interner, *label, "Effect")).collect();
    let labels = labels.join(", ");
    match (labels.is_empty(), row.tail().map(|tail| vars.name(tail))) {
        (true, None) => String::new(),
        (true, Some(tail)) => format!("<{tail}> "),
        (false, None) => format!("<{labels}> "),
        (false, Some(tail)) => format!("<{labels} | {tail}> "),
    }
}

/// `name`'s text, or `kind#n` for a symbol with none.
fn resolve_or(interner: &Interner, name: Identifier, kind: &str) -> String {
    interner
        .try_resolve(name)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{kind}#{}", name.as_u32()))
}

#[cfg(test)]
mod tests {
    use crate::{
        core::{
            CoreBinder, CoreBinderId, CoreDef, CoreEffectRow, CoreExpr, CoreProgram, CoreType,
            CoreVarRef, FluxRep,
        },
        diagnostics::position::Span,
        syntax::interner::Interner,
        types::{kind::Kind, type_constructor::TypeConstructor},
    };

    use super::{TypeVarNames, display_program_debug, display_program_readable, format_core_type};

    #[test]
    fn format_core_type_renders_explicit_semantic_forms() {
        let mut interner = Interner::new();
        let result = interner.intern("Result");
        let io = interner.intern("IO");

        let ty = CoreType::Forall(
            vec![(3, Kind::Type), (4, Kind::type1())],
            Box::new(CoreType::Function(
                vec![
                    CoreType::Adt(result, vec![CoreType::Var(3), CoreType::Int]),
                    CoreType::App(Box::new(CoreType::Var(4)), vec![CoreType::Var(3)]),
                    CoreType::Con(TypeConstructor::List),
                ],
                CoreEffectRow::new([io], Some(5)),
                Box::new(CoreType::Var(3)),
            )),
        );

        assert_eq!(
            format_core_type(&ty, &interner, &mut TypeVarNames::default()),
            "forall a, b. (Result<a, Int>, b<a>, List) -> <IO | c> a"
        );
    }

    /// `id : forall a. (a) -> a` with a parameter of its type variable, a
    /// parameter with another, one with no type, and one whose representation
    /// a pass changed.
    #[test]
    fn a_debug_dump_prints_each_binder_s_type() {
        let mut interner = Interner::new();
        let names = ["id", "x", "f", "raw", "n"].map(|name| interner.intern(name));
        let binder = |i: u32| CoreBinder::new(CoreBinderId(i), names[i as usize]);
        let mut program = CoreProgram::new(Vec::new(), Vec::new());
        let types = &mut program.types;
        let x = types.intern(CoreType::Var(7));
        let f = types.intern(CoreType::Function(
            vec![CoreType::Var(9)],
            CoreEffectRow::new([], Some(12)),
            Box::new(CoreType::Var(7)),
        ));
        let int = types.intern(CoreType::Int);
        let typed = |i: u32, ty| CoreBinder::typed(binder(i).id, binder(i).name, ty);
        let params = vec![
            typed(1, x),
            typed(2, f),
            CoreBinder { rep: Some(FluxRep::IntRep), ..binder(3) },
            CoreBinder { rep: Some(FluxRep::TaggedRep), ..typed(4, int) },
        ];
        let body = Box::new(CoreExpr::Var {
            var: CoreVarRef::resolved(&params[0]),
            span: Span::default(),
        });
        let lam = CoreExpr::Lam {
            params,
            param_types: Vec::new(),
            result_ty: None,
            body,
            span: Span::default(),
        };
        let mut def = CoreDef::new(binder(0), lam, false, Span::default());
        let function = CoreType::Function(
            vec![CoreType::Var(7)],
            CoreEffectRow::pure(),
            Box::new(CoreType::Var(7)),
        );
        def.result_ty = Some(CoreType::Forall(vec![(7, Kind::Type)], Box::new(function)));
        program.defs.push(def);

        assert_eq!(
            display_program_debug(&program, &interner),
            "def id : forall a. (a) -> a =\n\
             λx#1: a, f#2: (b) -> <c> a, raw#3: ? @Int, n#4: Int @Tagged.\n    x#1\n"
        );
        assert_eq!(
            display_program_readable(&program, &interner),
            "def id =\nλx, f, raw, n.\n    x\n"
        );
    }

    /// A nested function's own variables keep their names in its lambda, as a
    /// definition's do: `same`'s parameter is the `b` its type is quantified
    /// over, and not a third variable.
    #[test]
    fn a_debug_dump_names_a_nested_function_s_variables_once() {
        let mut interner = Interner::new();
        let names = ["outer", "x", "same", "y"].map(|name| interner.intern(name));
        let mut program = CoreProgram::new(Vec::new(), Vec::new());
        let identity = |var, bound: bool| {
            let function = CoreType::Function(
                vec![CoreType::Var(var)],
                CoreEffectRow::pure(),
                Box::new(CoreType::Var(var)),
            );
            if bound {
                CoreType::Forall(vec![(var, Kind::Type)], Box::new(function))
            } else {
                function
            }
        };
        let mut binder = |i: u32, ty| {
            let ty = program.types.intern(ty);
            CoreBinder::typed(CoreBinderId(i), names[i as usize], ty)
        };
        let (x, same, y) = (
            binder(1, CoreType::Var(7)),
            binder(2, identity(9, true)),
            binder(3, CoreType::Var(9)),
        );
        let lam = |param: CoreBinder, body| CoreExpr::Lam {
            params: vec![param],
            param_types: Vec::new(),
            result_ty: None,
            body: Box::new(body),
            span: Span::default(),
        };
        let var = |of: &CoreBinder| CoreExpr::Var {
            var: CoreVarRef::resolved(of),
            span: Span::default(),
        };
        let body = CoreExpr::LetRec {
            var: same,
            rhs: Box::new(lam(y, var(&y))),
            body: Box::new(var(&x)),
            span: Span::default(),
        };
        let outer = CoreBinder::new(CoreBinderId(0), names[0]);
        let mut def = CoreDef::new(outer, lam(x, body), false, Span::default());
        def.result_ty = Some(identity(7, true));
        program.defs.push(def);

        let dump = display_program_debug(&program, &interner);
        assert!(dump.contains("def outer : forall a. (a) -> a ="), "{dump}");
        assert!(dump.contains("letrec same#2: forall b. (b) -> b = (λy#3: b."), "{dump}");
    }
}
