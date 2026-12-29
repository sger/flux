use std::io::{Read, Write};

use crate::{
    bytecode::debug_info::{
        BreakSite, EffectSummary, FunctionDebugInfo, InstructionLocation, LocalVar, Location,
        SiteKind,
    },
    diagnostics::position::{Position, Span},
    runtime::{
        compiled_function::CompiledFunction,
        cons_cell::ConsCell,
        ctor_id::CtorId,
        handler_descriptor::HandlerDescriptor,
        perform_descriptor::PerformDescriptor,
        value::{AdtFields, AdtValue, Value},
    },
    syntax::Identifier,
};

pub(super) fn write_u16(writer: &mut impl Write, value: u16) -> std::io::Result<()> {
    writer.write_all(&value.to_le_bytes())
}

pub(super) fn write_u32(writer: &mut impl Write, value: u32) -> std::io::Result<()> {
    writer.write_all(&value.to_le_bytes())
}

fn write_i64(writer: &mut impl Write, value: i64) -> std::io::Result<()> {
    writer.write_all(&value.to_le_bytes())
}

fn write_f64(writer: &mut impl Write, value: f64) -> std::io::Result<()> {
    writer.write_all(&value.to_le_bytes())
}

fn write_symbol(writer: &mut impl Write, value: Identifier) -> std::io::Result<()> {
    write_u32(writer, value.as_u32())
}

pub(super) fn write_string(writer: &mut impl Write, value: &str) -> std::io::Result<()> {
    let bytes = value.as_bytes();
    write_u32(writer, bytes.len() as u32)?;
    writer.write_all(bytes)
}

pub(super) fn read_u16(reader: &mut impl Read) -> Option<u16> {
    let mut buf = [0u8; 2];
    reader.read_exact(&mut buf).ok()?;
    Some(u16::from_le_bytes(buf))
}

pub(super) fn read_u32(reader: &mut impl Read) -> Option<u32> {
    let mut buf = [0u8; 4];
    reader.read_exact(&mut buf).ok()?;
    Some(u32::from_le_bytes(buf))
}

fn read_i64(reader: &mut impl Read) -> Option<i64> {
    let mut buf = [0u8; 8];
    reader.read_exact(&mut buf).ok()?;
    Some(i64::from_le_bytes(buf))
}

fn read_f64(reader: &mut impl Read) -> Option<f64> {
    let mut buf = [0u8; 8];
    reader.read_exact(&mut buf).ok()?;
    Some(f64::from_le_bytes(buf))
}

fn read_symbol(reader: &mut impl Read) -> Option<Identifier> {
    Some(Identifier::new(read_u32(reader)?))
}

pub(super) fn read_string(reader: &mut impl Read) -> Option<String> {
    let len = read_u32(reader)? as usize;
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).ok()?;
    String::from_utf8(buf).ok()
}

/// Stands in for a module unit's own source file. The store shares units
/// between copies of a program, so the path a unit was built at may be gone
/// where it's loaded; the loader substitutes the module's current path.
/// Paths can't contain NUL.
const OWN_FILE: &str = "\0own-file";

pub(super) fn write_object(writer: &mut impl Write, obj: &Value) -> std::io::Result<()> {
    write_object_naming(writer, obj, None)
}

/// [`write_object`], writing `own_file` in debug tables as [`OWN_FILE`].
pub(super) fn write_object_naming(
    writer: &mut impl Write,
    obj: &Value,
    own_file: Option<&str>,
) -> std::io::Result<()> {
    match obj {
        Value::Integer(value) => {
            writer.write_all(&[0])?;
            write_i64(writer, *value)
        }
        Value::Float(value) => {
            writer.write_all(&[1])?;
            write_f64(writer, *value)
        }
        Value::String(value) => {
            writer.write_all(&[2])?;
            write_string(writer, value)
        }
        Value::Function(func) => {
            writer.write_all(&[3])?;
            write_u16(writer, func.num_locals as u16)?;
            write_u16(writer, func.num_parameters as u16)?;
            write_u32(writer, func.instructions.len() as u32)?;
            writer.write_all(&func.instructions)?;
            write_function_debug_info_naming(writer, func.debug_info.as_ref(), own_file)
        }
        Value::Boolean(value) => {
            writer.write_all(&[4])?;
            writer.write_all(&[u8::from(*value)])
        }
        Value::None => writer.write_all(&[5]),
        Value::EmptyList => writer.write_all(&[6]),
        Value::Some(value) => {
            writer.write_all(&[7])?;
            write_object_naming(writer, value, own_file)
        }
        Value::Left(value) => {
            writer.write_all(&[8])?;
            write_object_naming(writer, value, own_file)
        }
        Value::Right(value) => {
            writer.write_all(&[9])?;
            write_object_naming(writer, value, own_file)
        }
        // Tag 10 was BaseFunction (removed). Keep tag reserved for backward compat.
        Value::Array(values) => {
            writer.write_all(&[11])?;
            write_u32(writer, values.len() as u32)?;
            for value in values.iter() {
                write_object_naming(writer, value, own_file)?;
            }
            Ok(())
        }
        Value::Tuple(values) => {
            writer.write_all(&[12])?;
            write_u32(writer, values.len() as u32)?;
            for value in values.iter() {
                write_object_naming(writer, value, own_file)?;
            }
            Ok(())
        }
        Value::AdtUnit(name) => {
            writer.write_all(&[13])?;
            write_string(writer, name.name())
        }
        Value::Cons(cell) => {
            writer.write_all(&[14])?;
            write_object_naming(writer, &cell.head, own_file)?;
            write_object_naming(writer, &cell.tail, own_file)
        }
        Value::Adt(adt) => {
            writer.write_all(&[15])?;
            write_string(writer, adt.constructor.name())?;
            write_u32(writer, adt.fields.len() as u32)?;
            for field in adt.fields.iter() {
                write_object_naming(writer, field, own_file)?;
            }
            Ok(())
        }
        Value::HandlerDescriptor(desc) => {
            writer.write_all(&[16])?;
            write_symbol(writer, desc.effect)?;
            write_string(writer, &desc.effect_name)?;
            write_u32(writer, desc.ops.len() as u32)?;
            for (op, op_name) in desc.ops.iter().zip(desc.op_names.iter()) {
                write_symbol(writer, *op)?;
                write_string(writer, op_name)?;
            }
            writer.write_all(&[u8::from(desc.has_state)])?;
            writer.write_all(&[u8::from(desc.is_discard)])?;
            writer.write_all(&[desc.kind as u8])
        }
        Value::PerformDescriptor(desc) => {
            writer.write_all(&[17])?;
            write_symbol(writer, desc.effect)?;
            write_symbol(writer, desc.op)?;
            write_string(writer, &desc.effect_name)?;
            write_string(writer, &desc.op_name)
        }
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("unsupported constant type: {}", obj.type_name()),
        )),
    }
}

pub(super) fn read_object(reader: &mut impl Read) -> Option<Value> {
    read_object_naming(reader, None)
}

/// [`read_object`], reading [`OWN_FILE`] in debug tables as `own_file`.
pub(super) fn read_object_naming(reader: &mut impl Read, own_file: Option<&str>) -> Option<Value> {
    let mut tag = [0u8; 1];
    reader.read_exact(&mut tag).ok()?;
    match tag[0] {
        0 => Some(Value::Integer(read_i64(reader)?)),
        1 => Some(Value::Float(read_f64(reader)?)),
        2 => Some(Value::String(read_string(reader)?.into())),
        3 => {
            let num_locals = read_u16(reader)? as usize;
            let num_parameters = read_u16(reader)? as usize;
            let instructions_len = read_u32(reader)? as usize;
            let mut instructions = vec![0u8; instructions_len];
            reader.read_exact(&mut instructions).ok()?;
            let debug_info = read_function_debug_info_naming(reader, own_file);
            Some(Value::Function(std::sync::Arc::new(CompiledFunction::new(
                instructions,
                num_locals,
                num_parameters,
                debug_info,
            ))))
        }
        4 => {
            let mut value = [0u8; 1];
            reader.read_exact(&mut value).ok()?;
            Some(Value::Boolean(value[0] != 0))
        }
        5 => Some(Value::None),
        6 => Some(Value::EmptyList),
        7 => Some(Value::Some(std::rc::Rc::new(read_object_naming(reader, own_file)?))),
        8 => Some(Value::Left(std::rc::Rc::new(read_object_naming(reader, own_file)?))),
        9 => Some(Value::Right(std::rc::Rc::new(read_object_naming(reader, own_file)?))),
        10 => {
            // Tag 10 was BaseFunction (removed). Skip 1 byte for compat.
            let mut value = [0u8; 1];
            reader.read_exact(&mut value).ok()?;
            Some(Value::None)
        }
        11 => {
            let len = read_u32(reader)? as usize;
            let mut values = Vec::with_capacity(len);
            for _ in 0..len {
                values.push(read_object_naming(reader, own_file)?);
            }
            Some(Value::Array(std::rc::Rc::new(values)))
        }
        12 => {
            let len = read_u32(reader)? as usize;
            let mut values = Vec::with_capacity(len);
            for _ in 0..len {
                values.push(read_object_naming(reader, own_file)?);
            }
            Some(Value::Tuple(std::rc::Rc::new(values)))
        }
        13 => Some(Value::AdtUnit(CtorId::new(&read_string(reader)?))),
        14 => {
            let head = read_object_naming(reader, own_file)?;
            let tail = read_object_naming(reader, own_file)?;
            Some(ConsCell::cons(head, tail))
        }
        15 => {
            let constructor = CtorId::new(&read_string(reader)?);
            let len = read_u32(reader)? as usize;
            let mut fields = Vec::with_capacity(len);
            for _ in 0..len {
                fields.push(read_object_naming(reader, own_file)?);
            }
            Some(Value::Adt(std::rc::Rc::new(AdtValue {
                constructor,
                fields: AdtFields::from_vec(fields),
            })))
        }
        16 => {
            let effect = read_symbol(reader)?;
            let effect_name = read_string(reader)?.into_boxed_str();
            let len = read_u32(reader)? as usize;
            let mut ops = Vec::with_capacity(len);
            let mut op_names = Vec::with_capacity(len);
            for _ in 0..len {
                ops.push(read_symbol(reader)?);
                op_names.push(read_string(reader)?.into_boxed_str());
            }
            let mut has_state = [0u8; 1];
            reader.read_exact(&mut has_state).ok()?;
            let mut is_discard = [0u8; 1];
            reader.read_exact(&mut is_discard).ok()?;
            let mut kind = [0u8; 1];
            reader.read_exact(&mut kind).ok()?;
            Some(Value::HandlerDescriptor(std::rc::Rc::new(HandlerDescriptor {
                effect,
                effect_name,
                ops,
                op_names,
                has_state: has_state[0] != 0,
                is_discard: is_discard[0] != 0,
                kind: crate::aether::tail_resumptive::HandleKind::from_u8(kind[0])?,
            })))
        }
        17 => Some(Value::PerformDescriptor(std::rc::Rc::new(PerformDescriptor {
            effect: read_symbol(reader)?,
            op: read_symbol(reader)?,
            effect_name: read_string(reader)?.into_boxed_str(),
            op_name: read_string(reader)?.into_boxed_str(),
        }))),
        _ => None,
    }
}

pub(super) fn write_function_debug_info(
    writer: &mut impl Write,
    debug_info: Option<&FunctionDebugInfo>,
) -> std::io::Result<()> {
    write_function_debug_info_naming(writer, debug_info, None)
}

pub(super) fn write_function_debug_info_naming(
    writer: &mut impl Write,
    debug_info: Option<&FunctionDebugInfo>,
    own_file: Option<&str>,
) -> std::io::Result<()> {
    match debug_info {
        None => writer.write_all(&[0]),
        Some(info) => {
            writer.write_all(&[1])?;
            match &info.name {
                None => writer.write_all(&[0])?,
                Some(name) => {
                    writer.write_all(&[1])?;
                    write_string(writer, name)?;
                }
            }
            write_u32(writer, info.files.len() as u32)?;
            for file in &info.files {
                let named = if own_file == Some(file.as_str()) { OWN_FILE } else { file };
                write_string(writer, named)?;
            }
            write_u32(writer, info.locations.len() as u32)?;
            for entry in &info.locations {
                write_u32(writer, entry.offset as u32)?;
                match &entry.location {
                    None => writer.write_all(&[0])?,
                    Some(location) => {
                        writer.write_all(&[1])?;
                        write_u32(writer, location.file_id)?;
                        write_span(writer, &location.span)?;
                    }
                }
            }
            match &info.boundary_location {
                None => writer.write_all(&[0])?,
                Some(location) => {
                    writer.write_all(&[1])?;
                    write_u32(writer, location.file_id)?;
                    write_span(writer, &location.span)?;
                }
            }
            let effect_tag = match info.effect_summary {
                EffectSummary::Pure => 0u8,
                EffectSummary::Unknown => 1u8,
                EffectSummary::HasEffects => 2u8,
            };
            writer.write_all(&[effect_tag])?;
            write_debug_tables(writer, info)
        }
    }
}

fn write_opt_location(writer: &mut impl Write, location: Option<&Location>) -> std::io::Result<()> {
    match location {
        None => writer.write_all(&[0]),
        Some(location) => {
            writer.write_all(&[1])?;
            write_u32(writer, location.file_id)?;
            write_span(writer, &location.span)
        }
    }
}

fn read_opt_location(reader: &mut impl Read) -> Option<Option<Location>> {
    let mut flag = [0u8; 1];
    reader.read_exact(&mut flag).ok()?;
    if flag[0] == 0 {
        return Some(None);
    }
    let file_id = read_u32(reader)?;
    let span = read_span(reader)?;
    Some(Some(Location { file_id, span }))
}

/// The debugger tables (proposal 0188 S2): stop sites, local variables and
/// captured-value names.
fn write_debug_tables(writer: &mut impl Write, info: &FunctionDebugInfo) -> std::io::Result<()> {
    write_u32(writer, info.sites.len() as u32)?;
    for site in &info.sites {
        let kind = SiteKind::ALL
            .iter()
            .position(|kind| *kind == site.kind)
            .expect("every site kind is in SiteKind::ALL") as u8;
        writer.write_all(&[kind])?;
        write_u32(writer, site.ip as u32)?;
        write_opt_location(writer, site.location.as_ref())?;
    }
    write_u32(writer, info.locals.len() as u32)?;
    for local in &info.locals {
        write_u32(writer, local.slot)?;
        write_string(writer, &local.name)?;
        write_u32(writer, local.start_ip as u32)?;
        write_u32(writer, local.end_ip as u32)?;
        writer.write_all(&[u8::from(local.artificial)])?;
    }
    write_u32(writer, info.free_names.len() as u32)?;
    for name in &info.free_names {
        write_string(writer, name)?;
    }
    Ok(())
}

fn read_debug_tables(
    reader: &mut impl Read,
) -> Option<(Vec<BreakSite>, Vec<LocalVar>, Vec<String>)> {
    let sites_len = read_u32(reader)? as usize;
    let mut sites = Vec::with_capacity(sites_len);
    for _ in 0..sites_len {
        let mut kind = [0u8; 1];
        reader.read_exact(&mut kind).ok()?;
        let kind = *SiteKind::ALL.get(kind[0] as usize)?;
        let ip = read_u32(reader)? as usize;
        let location = read_opt_location(reader)?;
        sites.push(BreakSite { kind, ip, location });
    }
    let locals_len = read_u32(reader)? as usize;
    let mut locals = Vec::with_capacity(locals_len);
    for _ in 0..locals_len {
        let slot = read_u32(reader)?;
        let name = read_string(reader)?;
        let start_ip = read_u32(reader)? as usize;
        let end_ip = read_u32(reader)? as usize;
        let mut artificial = [0u8; 1];
        reader.read_exact(&mut artificial).ok()?;
        locals.push(LocalVar { slot, name, start_ip, end_ip, artificial: artificial[0] != 0 });
    }
    let free_len = read_u32(reader)? as usize;
    let mut free_names = Vec::with_capacity(free_len);
    for _ in 0..free_len {
        free_names.push(read_string(reader)?);
    }
    Some((sites, locals, free_names))
}

pub(super) fn read_function_debug_info(reader: &mut impl Read) -> Option<FunctionDebugInfo> {
    read_function_debug_info_naming(reader, None)
}

pub(super) fn read_function_debug_info_naming(
    reader: &mut impl Read,
    own_file: Option<&str>,
) -> Option<FunctionDebugInfo> {
    let mut flag = [0u8; 1];
    reader.read_exact(&mut flag).ok()?;
    if flag[0] == 0 {
        return None;
    }

    let mut name_flag = [0u8; 1];
    reader.read_exact(&mut name_flag).ok()?;
    let name = if name_flag[0] == 0 { None } else { Some(read_string(reader)?) };

    let files_len = read_u32(reader)? as usize;
    let mut files = Vec::with_capacity(files_len);
    for _ in 0..files_len {
        let file = read_string(reader)?;
        files.push(match own_file {
            Some(own) if file == OWN_FILE => own.to_string(),
            _ => file,
        });
    }

    let locations_len = read_u32(reader)? as usize;
    let mut locations = Vec::with_capacity(locations_len);
    for _ in 0..locations_len {
        let offset = read_u32(reader)? as usize;
        let mut loc_flag = [0u8; 1];
        reader.read_exact(&mut loc_flag).ok()?;
        let location = if loc_flag[0] == 0 {
            None
        } else {
            let file_id = read_u32(reader)?;
            let span = read_span(reader)?;
            Some(Location { file_id, span })
        };
        locations.push(InstructionLocation { offset, location });
    }

    let mut boundary_flag = [0u8; 1];
    reader.read_exact(&mut boundary_flag).ok()?;
    let boundary_location = if boundary_flag[0] == 0 {
        None
    } else {
        let file_id = read_u32(reader)?;
        let span = read_span(reader)?;
        Some(Location { file_id, span })
    };

    let mut effect_tag = [0u8; 1];
    reader.read_exact(&mut effect_tag).ok()?;
    let effect_summary = match effect_tag[0] {
        0 => EffectSummary::Pure,
        1 => EffectSummary::Unknown,
        2 => EffectSummary::HasEffects,
        _ => EffectSummary::Unknown,
    };

    let (sites, locals, free_names) = read_debug_tables(reader)?;

    Some(
        FunctionDebugInfo::new(name, files, locations)
            .with_boundary_location(boundary_location)
            .with_effect_summary(effect_summary)
            .with_debug_tables(sites, locals, free_names),
    )
}

fn write_position(writer: &mut impl Write, position: &Position) -> std::io::Result<()> {
    write_u32(writer, position.line as u32)?;
    write_u32(writer, position.column as u32)?;
    Ok(())
}

fn read_position(reader: &mut impl Read) -> Option<Position> {
    Some(Position::new(read_u32(reader)? as usize, read_u32(reader)? as usize))
}

fn write_span(writer: &mut impl Write, span: &Span) -> std::io::Result<()> {
    write_position(writer, &span.start)?;
    write_position(writer, &span.end)?;
    Ok(())
}

fn read_span(reader: &mut impl Read) -> Option<Span> {
    let start = read_position(reader)?;
    let end = read_position(reader)?;
    Some(Span::new(start, end))
}
