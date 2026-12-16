//! The sets of defines that the backends' tests compile each program with.

use std::collections::BTreeSet;
use std::fmt::Write;

use mln_gfx::projection_variant::ProjectionVariant;
use mln_gfx::shaders::program::{GLOBE_DEFINE, Program, TERRAIN_DEFINE};

/// A set of defines a program compiles with.
#[derive(Debug)]
pub struct Variant {
    pub name: String,
    /// The projection variant it compiles.
    pub projection: ProjectionVariant,
    /// No property is a uniform: the vertex stage reads every attribute.
    pub per_vertex: bool,
    /// The `#define` lines.
    pub defines: String,
}

/// The `#define` lines of the projection `variant`, and a uniform define per
/// name.
fn defines<'a>(program: &Program, variant: ProjectionVariant, uniforms: impl IntoIterator<Item = &'a str>) -> String {
    let mut defines = String::new();
    if program.clip_layer_depth {
        let _ = writeln!(defines, "#define CLIP_LAYER_DEPTH");
    }
    if variant.is_globe() {
        let _ = writeln!(defines, "#define {GLOBE_DEFINE}");
    }
    if variant.stands() {
        let _ = writeln!(defines, "#define {TERRAIN_DEFINE}");
    }
    for name in uniforms {
        let _ = writeln!(defines, "#define HAS_UNIFORM_u_{name}");
    }
    defines
}

/// In each of `projections`, the projection variants of `program`: every
/// property of `program` per vertex and every one as a uniform; with `all`,
/// also each property alone as a uniform; and every property per vertex
/// with each of the program's variant defines
/// ([`Program::variant_defines`]).
#[must_use]
pub fn variants(program: &Program, projections: &[ProjectionVariant], all: bool) -> Vec<Variant> {
    let properties: Vec<&str> = program.properties.iter().map(|property| property.name).collect();
    let mut variants = Vec::new();
    for &projection in projections {
        let mut push = |name: &str, per_vertex: bool, defines: String| {
            variants.push(Variant { name: format!("{projection:?}, {name}"), projection, per_vertex, defines });
        };
        push("no uniforms", true, defines(program, projection, []));
        push("all uniforms", false, defines(program, projection, properties.iter().copied()));
        if all {
            for &name in &properties {
                push(&format!("uniform {name}"), false, defines(program, projection, [name]));
            }
        }
        for define in program.variant_defines() {
            push(define, true, format!("{}#define {define}\n", defines(program, projection, [])));
        }
        for (name, rows) in row_variants(program) {
            push(&name, true, format!("{}{rows}", defines(program, projection, [])));
        }
    }
    variants
}

/// The define of the variants that read paint values from a table of rows,
/// `mln_engine::draw::rows::FEATURE_ROWS_DEFINE`.
const FEATURE_ROWS: &str = "FEATURE_ROWS";

/// The defines that layers' draws that read rows set without a program
/// variant of their own: values that vary by feature in the draw
/// (`PER_FEATURE`, `PER_FEATURE_COLOR`), and rows past a vertex's 16 bits
/// (`FEATURE_STREAM`, `FEATURE_WORD`).
const ROW_DRAW_DEFINES: [&str; 4] = ["PER_FEATURE", "PER_FEATURE_COLOR", "FEATURE_STREAM", "FEATURE_WORD"];

/// The variants of `program` that read paint values from rows, where its
/// GLSL has them, as `#define` lines: with `FEATURE_ROWS` alone, with each
/// other variant define and each of [`ROW_DRAW_DEFINES`] that it tests, and
/// with all of those at once; and with `ROW_INLINE` where its uniform
/// blocks have an `inline_row`. Each has every `ROW_<NAME>` of its GLSL, so
/// that every property reads its row. A table's properties are a quad
/// apart, so that some read past the quads `load_row` loads; an inline
/// row's stay within its two quads.
fn row_variants(program: &Program) -> Vec<(String, String)> {
    let Some(source) = program.sources.glsl else {
        return Vec::new();
    };
    let stages = [source.vertex, source.fragment];
    let names = row_names(&stages);
    let offsets = |offset: &dyn Fn(usize) -> usize| -> String {
        let mut lines = String::new();
        for (i, name) in names.iter().enumerate() {
            let _ = writeln!(lines, "#define {name} {}u", offset(i));
        }
        lines
    };
    let tests = |define: &str| stages.iter().any(|glsl| mentions(glsl, define));
    let draw_defines: Vec<&str> = ROW_DRAW_DEFINES.into_iter().filter(|define| tests(define)).collect();
    let define_lines = |defines: &[&str]| -> String {
        let mut lines = String::new();
        for define in defines {
            let _ = writeln!(lines, "#define {define}");
        }
        lines
    };
    let mut variants = Vec::new();
    let variant_defines = program.variant_defines();
    if variant_defines.contains(&FEATURE_ROWS) {
        let table =
            format!("#define {FEATURE_ROWS}\n#define ROW_QUADS {}u\n{}", names.len().max(1), offsets(&|i| 4 * i));
        variants.push(("rows".to_owned(), table.clone()));
        let mut extras: Vec<&str> = variant_defines.into_iter().filter(|&define| define != FEATURE_ROWS).collect();
        extras.extend(draw_defines.iter().filter(|define| !extras.contains(define)).collect::<Vec<_>>());
        for &define in &extras {
            variants.push((format!("rows, {define}"), format!("{table}{}", define_lines(&[define]))));
        }
        if draw_defines.len() > 1 {
            let all = format!("{table}{}", define_lines(&draw_defines));
            variants.push((format!("rows, {}", draw_defines.join(", ")), all));
        }
    }
    if tests("inline_row") {
        let per_feature: Vec<&str> = draw_defines.iter().copied().filter(|&define| define == "PER_FEATURE").collect();
        let inline = format!("#define ROW_INLINE\n{}{}", define_lines(&per_feature), offsets(&|i| 4 * (i % 2)));
        variants.push(("inline row".to_owned(), inline));
    }
    variants
}

/// Whether `glsl` names `identifier`, not only an identifier that starts
/// with it.
fn mentions(glsl: &str, identifier: &str) -> bool {
    glsl.match_indices(identifier).any(|(start, _)| {
        !glsl[start + identifier.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The `ROW_<NAME>` defines that `stages` test: where a property is in a
/// draw's row.
fn row_names(stages: &[&str]) -> BTreeSet<String> {
    const NOT_PROPERTIES: [&str; 5] = ["ROW_QUADS", "ROW_INLINE", "ROW_ALIGNMENT", "ROW_TEXELS", "ROW_TEXELS_SHIFT"];
    let mut names = BTreeSet::new();
    for glsl in stages {
        for (start, _) in glsl.match_indices("ROW_") {
            if glsl[..start].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
                continue;
            }
            let rest = &glsl[start..];
            let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(rest.len());
            names.insert(rest[..end].to_owned());
        }
    }
    names.retain(|name| !NOT_PROPERTIES.contains(&name.as_str()));
    names
}
