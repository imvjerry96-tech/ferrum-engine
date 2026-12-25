//! Reading scripts: which properties and functions a file has, and whether
//! they make sense, as far as that can be told without running them.

use std::{
    cell::{Cell, Ref, RefCell},
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::SystemTime,
};

use ferrum_asset::Assets;
use ferrum_core::most_like;
use ferrum_object::{Class, Field, Property, Value};
use rhai::{
    AST, ASTNode, Dynamic, Engine, EvalAltResult, Expr, FnCallExpr, Map, ParseError, ParseErrorType, Position, Scope,
    Stmt, Token, module_resolvers::DummyModuleResolver,
};

use crate::{
    actor::{ScriptActor, innermost},
    context::constant,
    library::{self, Marked, to_value},
};

/// Functions that the engine calls, and what it gives them.
const EVENTS: &[(&str, &[&str])] = &[
    ("construct", &[]),
    ("begin_play", &[]),
    ("tick", &["dt"]),
    ("late_tick", &["dt"]),
    ("player_input", &["dt"]),
    ("begin_overlap", &["other"]),
    ("end_overlap", &["other"]),
    ("animation_event", &["name"]),
    ("teleported", &[]),
    ("arrived", &[]),
    ("gave_up", &[]),
    ("joint_broke", &["joint"]),
    ("end_play", &[]),
];

/// A constant that scripts can have.
const RUNS_AT_GUESTS: &str = "RUNS_AT_GUESTS";

/// Functions whose first argument names a file, and what that has to be.
const FILES: &[(&str, &str)] = &[
    ("play_sound", "sound"),
    ("play_sound_everywhere", "sound"),
    ("play_music", "sound"),
    ("spawn_effect", "effect"),
    ("spawn", "class"),
    ("ui_show", "widget"),
    ("ui_hide", "widget"),
    ("open_level", "level"),
];

/// Names with one of these endings are files.
const ENDINGS: &[&str] =
    &["ron", "rhai", "glb", "gltf", "png", "jpg", "txt", "wav", "ogg", "mp3", "flac", "ttf", "otf"];

/// They belong to the language, so that nobody has registered them.
const KEYWORDS: &[&str] = &["print", "debug", "type_of", "is_def_var", "is_def_fn", "Fn", "call", "curry", "is_shared"];

/// The files that something was made from, with the time they were saved.
#[derive(Default)]
pub(crate) struct Sources(Vec<(String, Option<SystemTime>)>);

impl Sources {
    pub fn are_current(&self, assets: &Assets) -> bool {
        self.0.iter().all(|(file, version)| assets.version(file) == *version)
    }

    pub fn are_named_in(&self, problem: &str) -> bool {
        self.0.iter().any(|(file, _)| problem.contains(file.as_str()))
    }
}

/// A file that was read and checked.
pub(crate) struct Script {
    pub file: String,
    pub class: &'static Class,
    pub ast: AST,
    /// Values that every actor starts with.
    pub defaults: Map,
    /// Values that all actors share and nobody changes.
    pub constants: Map,
    /// What its functions name, besides what its properties do.
    pub content: Vec<(&'static str, String)>,
    /// Ticks after physics has moved everything.
    pub is_late: bool,
    /// Every computer runs it, see [`Actor::runs_at_guests`].
    ///
    /// [`Actor::runs_at_guests`]: ferrum_engine::Actor::runs_at_guests
    pub runs_at_guests: bool,
    /// It took too long, and is not run any more.
    pub is_stopped: Cell<bool>,
    /// Names with the number of parameters, and the file they come from.
    functions: BTreeMap<(String, usize), String>,
    /// Which values each function of the language can take.
    signatures: Signatures,
}

impl Script {
    pub fn has(&self, function: &str, parameters: usize) -> bool {
        // Most scripts have only a few functions.
        self.functions.keys().any(|(name, count)| name == function && *count == parameters)
    }

    pub fn no_function(&self, name: &str, parameters: usize) -> String {
        let own = self.functions.keys().filter(|(name, _)| !name.starts_with("anon$"));
        let own: Vec<_> = own.map(|(name, count)| format!("{name}/{count}")).collect();
        format!(
            "{}: there is no function `{name}` that takes {parameters} values; it has {}",
            self.file,
            own.join(", ")
        )
    }

    /// Says what went wrong in a function and where.
    pub fn explain(&self, function: &str, error: &EvalAltResult) -> String {
        // The innermost function knows best.
        let (mut function, mut error) = (function, error);
        while let EvalAltResult::ErrorInFunctionCall(name, _, inner, _) = error {
            (function, error) = (name, inner);
        }
        let file = self.functions.iter().find(|((name, _), _)| name == function).map_or(&self.file, |(_, file)| file);
        if let EvalAltResult::ErrorTooManyOperations(_) = error {
            return format!("{file}: `{function}` takes too long. The script rests until its file is saved again");
        }
        let mut message = message(error);
        // The number of values was checked before, so it has to be the types.
        if let EvalAltResult::ErrorFunctionNotFound(call, _) = error
            && let Some((name, given)) = call.split_once(" (")
            && let Some(known) = self.signatures.get(name)
        {
            let given: Vec<_> = given.trim_end_matches(')').split(", ").map(simple).collect();
            let simple = |types: &Vec<String>| types.iter().map(|kind| simple(kind)).collect::<Vec<_>>().join(", ");
            let known: Vec<_> = known.iter().map(|types| format!("({})", simple(types))).collect();
            message = format!("`{name}` cannot take ({}), it takes {}", given.join(", "), known.join(" or "));
        }
        describe(file, &message, error.position())
    }
}

/// The words that scripts and levels use for kinds of values.
fn simple(kind: &str) -> &str {
    match kind.rsplit("::").next().unwrap_or(kind) {
        "i64" => "int",
        "f64" => "float",
        "Dynamic" => "any",
        "String" | "ImmutableString" | "&str" | "str" => "string",
        "()" => "nothing",
        _ => kind,
    }
}

fn describe(file: &str, message: &str, position: Position) -> String {
    match position.line() {
        Some(line) => format!("{file}:{line}: {message}"),
        None => format!("{file}: {message}"),
    }
}

fn explain(mistake: &ParseErrorType) -> String {
    match mistake {
        ParseErrorType::AssignmentToInvalidLHS(_) => "what a function returns has to be kept before it can be \
                                                      changed, as in `let door = actor(\"Door\"); door.speed = 5;`"
            .to_owned(),
        mistake => mistake.to_string(),
    }
}

/// What the language says about a mistake, without the place.
fn message(error: &EvalAltResult) -> String {
    let text = match error {
        EvalAltResult::ErrorRuntime(value, _) => value.to_string(),
        error => error.to_string(),
    };
    let place = if error.position().is_none() { None } else { text.rsplit_once(" (line ") };
    place.map_or(text.as_str(), |(text, _)| text).to_owned()
}

type Signatures = std::rc::Rc<BTreeMap<String, Vec<Vec<String>>>>;

/// Turns files into scripts.
pub(crate) struct Compiler {
    /// Finds names that nobody has set.
    strict: RefCell<Engine>,
    /// Names that come after a dot somewhere, and that the engine will get to
    /// know as soon as no script is running.
    words: RefCell<BTreeSet<String>>,
    /// All of them so far.
    known_words: RefCell<BTreeSet<String>>,
    /// For the first look, when the constants are not known yet.
    loose: Engine,
    signatures: Signatures,
}

impl Compiler {
    pub fn new(extend: fn(&mut Engine)) -> Self {
        let engine = |is_strict: bool| {
            let mut engine = Engine::new();
            engine.set_strict_variables(is_strict).set_fail_on_invalid_map_property(true);
            // A script that never ends must not freeze the game.
            engine.set_max_operations(5_000_000).set_max_call_levels(64).set_max_expr_depths(256, 256);
            engine.set_module_resolver(DummyModuleResolver::new()).disable_symbol("eval");
            // The language keeps this word for later. We need it now.
            #[expect(deprecated, reason = "it is not, it only may change")]
            engine.on_parse_token(|token, _, _| match token {
                Token::Reserved(word) if *word == "spawn" => Token::Identifier(word),
                token => token,
            });
            library::register(&mut engine);
            extend(&mut engine);
            engine
        };
        let mut strict = engine(true);
        // Local variables have a number, so that this is only about others.
        #[expect(deprecated, reason = "it is not, it only may change")]
        strict.on_var(|name, index, _| Ok(if index == 0 { constant(name) } else { None }));
        let mut signatures: BTreeMap<String, Vec<Vec<String>>> = BTreeMap::new();
        for text in strict.gen_fn_signatures(true) {
            let Some((name, types)) = signature(&text) else { continue };
            signatures.entry(name).or_default().push(types);
        }
        for known in signatures.values_mut() {
            known.sort_by_key(|types| (types.len(), types.clone()));
        }
        Self {
            strict: strict.into(),
            words: RefCell::default(),
            known_words: RefCell::new(library::OWN.iter().map(|name| (*name).to_owned()).collect()),
            loose: engine(false),
            signatures: signatures.into(),
        }
    }

    pub fn engine(&self) -> Ref<'_, Engine> {
        // Without this, the engine looks for every property in vain before it
        // asks for it by name. That works as well, but takes twice as long.
        if !self.words.borrow().is_empty()
            && let Ok(mut engine) = self.strict.try_borrow_mut()
        {
            self.words.take().iter().for_each(|word| library::register_word(&mut engine, word));
        }
        self.strict.borrow()
    }

    /// `before` is the version that this one takes the place of. The files that
    /// were read are added to `sources`, also if there are mistakes in them.
    pub fn compile(
        &self,
        assets: &Arc<Assets>,
        file: &str,
        before: Option<&Script>,
        sources: &mut Sources,
    ) -> Result<Script, String> {
        let mut parts = Vec::new();
        read(assets, file, sources, &mut parts)?;

        // First, everything at the top of the files is worked out.
        let mut constants = Scope::new();
        let mut defaults = Map::new();
        let mut marks = BTreeMap::new();
        for (part, text) in &parts {
            let failed = |error: &ParseError| describe(part, &explain(&error.0), error.1);
            let ast = self.loose.compile_with_scope(&constants, text).map_err(|error| failed(&error))?;
            let mut scope = constants.clone();
            let known = scope.len();
            self.loose.run_ast_with_scope(&mut scope, &ast).map_err(|error| {
                let error = innermost(&error);
                describe(part, &message(error), error.position())
            })?;
            for (name, is_constant, value) in scope.iter().skip(known) {
                if is_constant {
                    constants.push_constant_dynamic(name, Marked::strip(value).0);
                } else if part != file {
                    return Err(format!(
                        "{part}: `{name}` is a variable, but only constants and functions can be shared"
                    ));
                } else if library::OWN.contains(&name) {
                    return Err(format!("{file}: every actor has a `{name}` already, take another name"));
                } else {
                    let (value, mark) = Marked::strip(value);
                    marks.insert(name.to_owned(), mark);
                    defaults.insert(name.into(), value);
                }
            }
        }

        // Then the functions, which know the constants.
        let mut functions = BTreeMap::new();
        let mut asts = Vec::new();
        for (part, text) in &parts {
            let ast = self.strict.borrow().compile_with_scope(&constants, text).map_err(|error| match &*error.0 {
                ParseErrorType::VariableUndefined(name) if defaults.contains_key(name.as_str()) => {
                    describe(part, &format!("`{name}` belongs to the actor, so it is `this.{name}`"), error.1)
                }
                kind => describe(part, &explain(kind), error.1),
            })?;
            for function in ast.iter_functions() {
                let place = (function.name.to_owned(), function.params.len());
                check_event(function.name, &function.params).map_err(|error| format!("{part}: {error}"))?;
                let other = functions.insert(place, part.clone());
                if let Some(other) = other.filter(|_| !function.name.starts_with("anon$")) {
                    return Err(format!("{part}: `{}` is also in {other}", function.name));
                }
            }
            asts.push((part, ast));
        }
        let mut content = BTreeSet::new();
        for (part, ast) in &asts {
            self.check(assets, part, ast, &functions, &mut content)?;
        }
        let has = |name: &str| functions.keys().any(|(function, _)| function == name);
        if has("tick") && has("late_tick") {
            return Err(format!("{file}: it can have `tick` or `late_tick`, not both"));
        }

        let runs_at_guests = match constants.get_value::<Dynamic>(RUNS_AT_GUESTS) {
            None => false,
            Some(value) => value.as_bool().map_err(|_| format!("{file}: {RUNS_AT_GUESTS} is either true or false"))?,
        };

        let text = &parts.last().expect("at least the file itself").1;
        let class = class(file, text, properties(text, &defaults, &marks), fields(&defaults, runs_at_guests), before);
        let merged = asts.iter().map(|(_, ast)| ast.clone_functions_only()).reduce(|all, ast| all.merge(&ast));
        Ok(Script {
            file: file.to_owned(),
            class,
            ast: merged.unwrap_or_default(),
            defaults,
            constants: constants.iter().map(|(name, _, value)| (name.into(), value)).collect(),
            content: content.into_iter().collect(),
            is_late: has("late_tick"),
            runs_at_guests,
            is_stopped: Cell::new(false),
            functions,
            signatures: self.signatures.clone(),
        })
    }

    /// Finds functions and files that do not exist. Whether the values fit can
    /// only be told when the functions are called.
    fn check(
        &self,
        assets: &Assets,
        file: &str,
        ast: &AST,
        own: &BTreeMap<(String, usize), String>,
        content: &mut BTreeSet<(&'static str, String)>,
    ) -> Result<(), String> {
        let mut result = Ok(());
        ast.walk(&mut |path: &[ASTNode]| {
            let found = match path.last() {
                Some(ASTNode::Expr(Expr::FnCall(call, at)) | ASTNode::Stmt(Stmt::FnCall(call, at))) => {
                    self.check_call(call, false, own, content).map_err(|error| (error, *at))
                }
                Some(ASTNode::Expr(Expr::MethodCall(call, at))) => {
                    self.check_call(call, true, own, content).map_err(|error| (error, *at))
                }
                Some(ASTNode::Expr(Expr::StringConstant(text, at))) => check_file(assets, text).map_err(|e| (e, *at)),
                Some(ASTNode::Expr(Expr::Property(word, _))) => {
                    let (.., name) = &**word;
                    if self.known_words.borrow_mut().insert(name.to_string()) {
                        self.words.borrow_mut().insert(name.to_string());
                    }
                    Ok(())
                }
                Some(ASTNode::Expr(Expr::DynamicConstant(value, at))) => {
                    check_files(assets, value).map_err(|error| (error, *at))
                }
                _ => Ok(()),
            };
            result = found.map_err(|(error, at)| describe(file, &error, at));
            result.is_ok()
        });
        result
    }

    fn check_call(
        &self,
        call: &FnCallExpr,
        is_method: bool,
        own: &BTreeMap<(String, usize), String>,
        content: &mut BTreeSet<(&'static str, String)>,
    ) -> Result<(), String> {
        let (name, given) = (call.name.as_str(), call.args.len());
        if call.is_operator_call() || KEYWORDS.contains(&name) {
            return Ok(());
        }
        if let (Some((_, kind)), Some(Expr::StringConstant(file, _))) =
            (FILES.iter().find(|(function, _)| *function == name), call.args.first())
        {
            content.insert((kind, file.to_string()));
        }
        // The value before the dot is the first of the language's functions.
        let count = given + usize::from(is_method);
        let native = self.signatures.get(name);
        let own_counts: Vec<usize> = own.keys().filter(|(own, _)| own == name).map(|(_, count)| *count).collect();
        if own_counts.contains(&given) || native.is_some_and(|all| all.iter().any(|types| types.len() == count)) {
            // Functions that are called later are named by a text.
            let later = matches!(name, "after" | "every").then(|| call.args.last()).flatten();
            return match later {
                Some(Expr::StringConstant(later, _)) if !own.contains_key(&(later.to_string(), 0)) => {
                    Err(format!("there is no function `{later}()` in this script"))
                }
                _ => Ok(()),
            };
        }
        if !own_counts.is_empty() || native.is_some() {
            let method = usize::from(is_method);
            let native = native.into_iter().flatten().filter_map(|types| types.len().checked_sub(method));
            let counts: BTreeSet<String> = own_counts.into_iter().chain(native).map(|n| n.to_string()).collect();
            let counts: Vec<String> = counts.into_iter().collect();
            return Err(format!("`{name}` takes {} values, not {given}", counts.join(" or ")));
        }
        let known = self.signatures.keys().chain(own.keys().map(|(name, _)| name));
        Err(match most_like(name, known.map(String::as_str)) {
            Some(other) => format!("there is no function `{name}`, did you mean `{other}`?"),
            None if is_method => {
                format!(
                    "there is no function `{name}` here; functions of other scripts are asked with `send(\"{name}\")`"
                )
            }
            None => format!("there is no function `{name}`"),
        })
    }
}

/// Takes `lerp(_: Vec3, _: Vec3, _: f64) -> Vec3` apart.
fn signature(text: &str) -> Option<(String, Vec<String>)> {
    let (name, rest) = text.split_once('(')?;
    let rest = rest.split_once(") ->").or_else(|| rest.rsplit_once(')')).map_or(rest, |(inside, _)| inside);
    let mut types = Vec::new();
    let mut depth = 0;
    for part in rest.split(',') {
        // Types with a comma inside, such as `Result<A, B>`, stay whole.
        if depth == 0 && !part.trim().is_empty() {
            let kind = part.split_once(": ").map_or(part, |(_, kind)| kind);
            types.push(kind.trim().trim_start_matches("&mut ").to_owned());
        }
        depth += part.matches('<').count() as i32 - part.matches('>').count() as i32;
    }
    Some((name.trim().to_owned(), types))
}

fn check_files(assets: &Assets, value: &Dynamic) -> Result<(), String> {
    if let Some(text) = value.read_lock::<rhai::ImmutableString>() {
        check_file(assets, &text)
    } else if let Some(list) = value.read_lock::<rhai::Array>() {
        list.iter().try_for_each(|value| check_files(assets, value))
    } else if let Some(map) = value.read_lock::<Map>() {
        map.values().try_for_each(|value| check_files(assets, value))
    } else {
        Ok(())
    }
}

/// Texts such as `sounds/door.ron` name files, which have to be there.
fn check_file(assets: &Assets, text: &str) -> Result<(), String> {
    let path = text.split_once('#').map_or(text, |(path, _)| path);
    let looks_like_file = path.contains('/')
        && !path.contains([' ', '{'])
        && path.rsplit_once('.').is_some_and(|(_, ending)| ENDINGS.contains(&ending));
    if looks_like_file { assets.find(path) } else { Ok(()) }
}

/// Reads a file, after those that it imports.
fn read(assets: &Assets, file: &str, sources: &mut Sources, parts: &mut Vec<(String, String)>) -> Result<(), String> {
    if sources.0.iter().any(|(known, _)| known == file) {
        return Ok(());
    }
    sources.0.push((file.to_owned(), assets.version(file)));
    let mut text = String::new();
    for (number, line) in assets.text(file)?.lines().enumerate() {
        // Lines keep their numbers.
        if let Some(path) = line.trim_start().strip_prefix("import ") {
            let path = path.trim().trim_end_matches(';').trim_end();
            let path = path
                .strip_prefix('"')
                .and_then(|path| path.strip_suffix('"'))
                .ok_or_else(|| format!("{file}:{}: imports look like `import \"scripts/shared.rhai\";`", number + 1))?;
            assets.find(path).map_err(|error| format!("{file}:{}: {error}", number + 1))?;
            read(assets, path, sources, parts)?;
        } else {
            text += line;
        }
        text.push('\n');
    }
    parts.push((file.to_owned(), text));
    Ok(())
}

fn check_event(name: &str, parameters: &[&str]) -> Result<(), String> {
    match EVENTS.iter().find(|(event, _)| *event == name) {
        Some((_, expected)) if expected.len() != parameters.len() => {
            Err(format!("it has to be `fn {name}({})`", expected.join(", ")))
        }
        _ => Ok(()),
    }
}

/// What the level can change: all variables at the top whose values can stand
/// in a level file. Those that start with `_` are nobody else's business.
fn properties(text: &str, defaults: &Map, marks: &BTreeMap<String, Marked>) -> Vec<Property> {
    // In the order of the file, not of the alphabet.
    let lines: Vec<&str> = text.lines().collect();
    let place = |name: &str| {
        let starts = |line: &&str| {
            let rest = line.strip_prefix("let ").map(str::trim_start).and_then(|line| line.strip_prefix(name));
            rest.is_some_and(|rest| rest.trim_start().starts_with(['=', ';']))
        };
        lines.iter().position(starts).unwrap_or(usize::MAX)
    };
    let shown = defaults.iter().filter(|(name, _)| !name.starts_with('_'));
    let mut found: Vec<_> = shown.map(|(name, value)| (place(name), name, value)).collect();
    found.sort_by_key(|(place, ..)| *place);
    let mut properties = Vec::new();
    for (place, name, value) in found {
        let Ok(value) = to_value(value) else { continue };
        let mark = marks.get(name.as_str());
        properties.push(Property {
            name: name.to_string().leak(),
            kind: kind(&value),
            category: "Script",
            doc: comment_above(&lines, place).leak(),
            min: mark.and_then(|mark| mark.range).map(|range| range.0),
            max: mark.and_then(|mark| mark.range).map(|range| range.1),
            asset: mark.map_or("", |mark| mark.kind),
            choices: &[],
            get: |actor, name| actor.downcast_ref::<ScriptActor>().expect("a scripted actor").value(name),
            set: |actor, name, value| {
                actor.downcast_ref::<ScriptActor>().expect("a scripted actor").set_value(name, value)
            },
        });
    }
    properties
}

/// Everything that an actor remembers, which guests need to know in a game that
/// is played together. If they run the script by themselves, what starts with
/// `_` is their own business.
fn fields(defaults: &Map, runs_at_guests: bool) -> Vec<Field> {
    let field = |name: &str| Field {
        name: name.to_owned().leak(),
        travels: !(runs_at_guests && name.starts_with('_')),
        pack: |actor, name, out| actor.downcast_ref::<ScriptActor>().expect("a scripted actor").pack(name, out),
        unpack: |actor, name, input| {
            actor.downcast_ref::<ScriptActor>().expect("a scripted actor").unpack(name, input).is_some()
        },
        is_near: |a, b| a == b,
    };
    defaults.keys().map(|name| field(name)).collect()
}

/// The words that the properties of other classes use.
fn kind(value: &Value) -> &'static str {
    match value {
        Value::Bool(_) => "bool",
        Value::Int(_) => "int",
        Value::Float(_) => "float",
        Value::Text(_) => "string",
        Value::Vector(_) => "vector",
    }
}

fn comment_above(lines: &[&str], place: usize) -> String {
    let above = lines.get(..place).unwrap_or_default().iter().rev();
    let mut above: Vec<&str> = above.map_while(|line| line.trim().strip_prefix("//")).collect();
    above.reverse();
    above.iter().map(|line| line.trim_start_matches('/').trim()).collect::<Vec<_>>().join(" ")
}

/// A class lives as long as the program. If nothing about it has changed, a
/// new version of a script keeps the one it has.
fn class(
    file: &str,
    text: &str,
    properties: Vec<Property>,
    fields: Vec<Field>,
    before: Option<&Script>,
) -> &'static Class {
    // A comment right above the first variable belongs to that.
    let lines: Vec<&str> = text.lines().collect();
    let first = lines.iter().position(|line| !line.trim().starts_with("//")).unwrap_or(lines.len());
    let is_about_file = lines.get(first).is_none_or(|line| line.trim().is_empty());
    let doc = if is_about_file { comment_above(&lines, first) } else { String::new() };
    let is_same = |a: &Property, b: &Property| {
        (a.name, a.kind, a.doc, a.asset, a.min, a.max) == (b.name, b.kind, b.doc, b.asset, b.min, b.max)
    };
    let old = before.map(|script| script.class).filter(|old| {
        old.doc == doc
            && old.properties.len() == properties.len()
            && old.properties.iter().zip(&properties).all(|(a, b)| is_same(a, b))
            && old.fields.iter().map(|field| field.name).eq(fields.iter().map(|field| field.name))
    });
    old.unwrap_or_else(|| {
        let (name, doc) = (file.to_owned().leak(), doc.leak());
        Box::leak(Box::new(Class { name, doc, properties: properties.leak(), fields: fields.leak() }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_are_taken_apart() {
        let (name, types) = signature("lerp(a: Vec3, _: Result<A, B>, _: f64) -> Vec3").unwrap();
        assert_eq!((name.as_str(), types.len()), ("lerp", 3), "{types:?}");
        assert_eq!(signature("time() -> f64").unwrap(), ("time".to_owned(), Vec::new()));
    }
}
