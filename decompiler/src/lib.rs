//! Decompiler for compiled InstallShield InstallScript.
//!
//! Supported inputs: `setup.inx` (InstallShield 6+, encrypted `aLuZ`), `.obs`
//! script objects, `.obl` script libraries and InstallShield 5 `setup.ins`.

pub mod debug;
pub mod decompile;
pub mod expr;
pub mod format;
pub mod ir;
pub mod is5_builtins;
pub mod lower;
pub mod newis;
pub mod oldis;
pub mod script;
pub mod simplify;
pub mod stream;
pub mod structure;
pub mod text;
pub mod types;
pub mod vars;

use format::HeaderKind;
use script::Script;

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Reconstructed InstallScript source (`.rul`).
    Decompile,
    /// Action listing per function.
    Disassemble,
    /// Graphviz DOT of every function's block graph.
    Cfg,
}

/// What the caller knows about an input file beyond its contents.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options<'a> {
    /// Contents of the `.dbg` file the script was compiled with, which
    /// restores the original names.
    pub symbols: Option<&'a [u8]>,
    /// Code page of the script's strings, by name (`windows-1251`, `cp932`,
    /// `shift_jis`...). Guessed from the strings when `None`.
    pub encoding: Option<&'a str>,
}

/// [`Options`] with its files parsed and its names looked up.
struct Context {
    symbols: Option<debug::DebugInfo>,
    encoding: Option<&'static encoding_rs::Encoding>,
}

impl Context {
    fn new(options: &Options) -> Result<Self> {
        Ok(Context {
            symbols: options.symbols.map(debug::parse_file).transpose()?,
            encoding: options.encoding.map(text::lookup).transpose()?,
        })
    }

    /// For the members of a library, which have no symbols of their own.
    fn without_symbols(&self) -> Self {
        Context {
            symbols: None,
            encoding: self.encoding,
        }
    }
}

/// Parses a single (already decrypted) script. Its strings are still to be
/// decoded with [`text::apply`].
pub fn parse_script(data: &[u8], kind: HeaderKind) -> Result<Script> {
    match kind {
        HeaderKind::Ins => oldis::parse(data),
        HeaderKind::Obs | HeaderKind::ALuZ => newis::parse(data, kind),
        HeaderKind::Dbg => Err("This is an InstallScript debug symbols file (.dbg), not a \
script. Decompile the setup.inx that was compiled with it instead."
            .into()),
        HeaderKind::Obl => Err("Script libraries can't be nested.".into()),
        HeaderKind::Unrecognized => Err(UNRECOGNIZED.into()),
    }
}

const UNRECOGNIZED: &str = "The input file is unrecognized. Expected a compiled InstallScript file: \
setup.inx, an .obs script object, an .obl script library or an InstallShield 5 setup.ins.";

/// Parses a script, attaches separately supplied debug symbols, which take
/// precedence over any embedded in the script, and decodes its strings.
fn parse_in_context(data: &[u8], kind: HeaderKind, context: &Context) -> Result<Script> {
    let mut script = parse_script(data, kind)?;
    if let Some(info) = &context.symbols
        && !debug::attach(&mut script, info.clone())
    {
        script.debug_note =
            Some("The supplied debug symbols belong to a different build and were ignored.".into());
    }
    text::apply(&mut script, context.encoding);
    Ok(script)
}

fn process(data: &[u8], kind: HeaderKind, context: &Context, mode: Mode) -> Result<String> {
    let script = parse_in_context(data, kind, context)?;
    Ok(match mode {
        Mode::Disassemble => script.listing(),
        Mode::Decompile => decompile::decompile(&script)?.source,
        Mode::Cfg => decompile::decompile(&script)?.dot,
    })
}

/// Runs the whole pipeline on the contents of an input file.
pub fn run(data: &[u8], mode: Mode) -> Result<String> {
    run_with(data, &Options::default(), mode)
}

/// Like [`run`], with the contents of the `.dbg` file the script was
/// compiled with, which restores the original names.
pub fn run_with_symbols(data: &[u8], symbols: Option<&[u8]>, mode: Mode) -> Result<String> {
    let options = Options {
        symbols,
        ..Default::default()
    };
    run_with(data, &options, mode)
}

/// Like [`run`], with what the caller knows about the input.
pub fn run_with(data: &[u8], options: &Options, mode: Mode) -> Result<String> {
    let context = Context::new(options)?;
    let mut data = data.to_vec();
    let kind = format::header_kind(&mut data);
    match kind {
        HeaderKind::Unrecognized => Err(UNRECOGNIZED.into()),
        HeaderKind::Obl => {
            let mut out = String::new();
            let context = context.without_symbols();
            for mut member in format::parse_library(&data)? {
                let kind = format::header_kind(&mut member.data);
                out.push_str(&format!("// ===== {} =====\n", member.name));
                match process(&member.data, kind, &context, mode) {
                    Ok(text) => out.push_str(&text),
                    Err(e) => out.push_str(&format!("// could not process {}: {e}\n", member.name)),
                }
                out.push('\n');
            }
            Ok(out)
        }
        _ => process(&data, kind, &context, mode),
    }
}

/// Both the source and the DOT graph from one decompilation.
pub fn decompile_with_cfg(data: &[u8], options: &Options) -> Result<decompile::Decompiled> {
    let context = Context::new(options)?;
    let mut data = data.to_vec();
    let kind = format::header_kind(&mut data);
    if kind == HeaderKind::Obl {
        return Ok(decompile::Decompiled {
            source: run_with(&data, options, Mode::Decompile)?,
            dot: run_with(&data, options, Mode::Cfg)?,
        });
    }
    decompile::decompile(&parse_in_context(&data, kind, &context)?)
}

/// The path of the `.dbg` file a compiled setup script was built with, as
/// recorded in the script (a path on the build machine).
pub fn debug_symbols_path(data: &[u8]) -> Option<String> {
    let mut data = data.to_vec();
    let kind = format::header_kind(&mut data);
    if kind != HeaderKind::ALuZ {
        return None;
    }
    let mut script = parse_script(&data, kind).ok()?;
    text::apply(&mut script, None);
    match script.debug_section {
        debug::Section::External(path) => Some(path),
        _ => None,
    }
}
