//! Actors whose class is a script.

use std::{
    any::Any,
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    rc::Rc,
    sync::Arc,
};

use ferrum_asset::Assets;
use ferrum_core::{Reader, Writer};
use ferrum_engine::{Actor, ActorId, ClassLoader, Ctx, TickGroup, World};
use ferrum_object::{Class, Object, Value};
use rhai::{CallFnOptions, Dynamic, EvalAltResult, FLOAT, Scope};

use crate::{
    context::{Fallible, Frame, State, enter},
    library::{Someone, fit, from_value, pack, to_value, unpack},
    script::{Compiler, Script, Sources},
    signatures::tidy,
};

/// Reads scripts and remembers them.
pub struct Scripts {
    compiler: Compiler,
    known: RefCell<HashMap<String, Entry>>,
    /// Problems are told only once, not in every frame.
    told: RefCell<BTreeSet<String>>,
}

struct Entry {
    /// The newest version, or what is wrong with it.
    script: Result<Rc<Script>, String>,
    /// The newest version without mistakes.
    good: Option<Rc<Script>>,
    sources: Sources,
}

impl Scripts {
    pub(crate) fn new(extend: fn(&mut rhai::Engine)) -> Self {
        Self { compiler: Compiler::new(extend), known: RefCell::default(), told: RefCell::default() }
    }

    /// The newest version of a script.
    pub(crate) fn load(&self, assets: &Arc<Assets>, file: &str) -> Result<Rc<Script>, String> {
        let known = self.known.borrow_mut().remove(file);
        let known = match known {
            Some(entry) if entry.sources.are_current(assets) => {
                let script = entry.script.clone();
                self.known.borrow_mut().insert(file.to_owned(), entry);
                return script;
            }
            known => known.and_then(|entry| entry.good),
        };
        let mut sources = Sources::default();
        let script = self.compiler.compile(assets, file, known.as_deref(), &mut sources).map(Rc::new);
        // What was wrong before may be told again if it still is.
        self.told.borrow_mut().retain(|problem| !sources.are_named_in(problem));
        let good = script.as_ref().ok().cloned().or(known);
        self.known.borrow_mut().insert(file.to_owned(), Entry { script: script.clone(), good, sources });
        script
    }

    fn tell(&self, problem: String) {
        if !self.told.borrow().contains(&problem) {
            ferrum_core::warn!("{problem}");
            self.told.borrow_mut().insert(problem);
        }
    }

    /// Everything that went wrong while scripts were running, since their
    /// files were saved last.
    pub fn problems(&self) -> Vec<String> {
        self.told.borrow().iter().cloned().collect()
    }

    /// Everything that the engine and the game add to the language, such as
    /// `Actor.send(string, any) -> any` and `Actor.location: Vec3`.
    pub fn signatures(&self) -> Vec<String> {
        tidy(self.compiler.engine().gen_fn_signatures(false))
    }
}

impl ClassLoader for Scripts {
    fn create(self: Rc<Self>, assets: &Arc<Assets>, file: &str) -> Result<Box<dyn Actor>, String> {
        let script = self.load(assets, file)?;
        let state = Rc::new(RefCell::new(script.defaults.clone()));
        Ok(Box::new(ScriptActor { scripts: self, script, state, problem: None }))
    }
}

/// An actor that a script brings to life.
pub struct ScriptActor {
    scripts: Rc<Scripts>,
    script: Rc<Script>,
    state: State,
    problem: Option<String>,
}

impl Object for ScriptActor {
    fn class(&self) -> &'static Class {
        self.script.class
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl ScriptActor {
    pub(crate) fn value(&self, name: &str) -> Value {
        let now = self.state.borrow().get(name).and_then(|value| to_value(value).ok());
        now.or_else(|| to_value(&self.script.defaults[name]).ok()).expect("a property has a plain value")
    }

    pub(crate) fn set_value(&self, name: &str, value: &Value) -> bool {
        let Some(value) = fit(&self.script.defaults[name], from_value(value)) else { return false };
        self.state.borrow_mut().insert(name.into(), value);
        true
    }

    pub(crate) fn pack(&self, name: &str, out: &mut Writer) {
        pack(self.state.borrow().get(name).unwrap_or(&Dynamic::UNIT), out);
    }

    pub(crate) fn unpack(&self, name: &str, input: &mut Reader) -> Option<()> {
        // Some things only make sense on the computer they come from.
        if let Some(value) = unpack(input, 0)? {
            self.state.borrow_mut().insert(name.into(), value);
        }
        Some(())
    }

    /// What is needed to run a function of the script.
    pub(crate) fn frame(&self, actor: ActorId) -> Frame {
        Frame { actor, scripts: self.scripts.clone(), script: self.script.clone(), state: self.state.clone() }
    }

    fn event(&self, ctx: &mut Ctx, name: &str, arguments: Vec<Dynamic>) {
        if self.script.has(name, arguments.len()) {
            run(ctx.world, self.frame(ctx.actor), name, arguments);
        }
    }
}

/// Calls a function of an actor's script.
pub(crate) fn call(world: &mut World, frame: Frame, name: &str, arguments: Vec<Dynamic>) -> Fallible<Dynamic> {
    let (scripts, script) = (frame.scripts.clone(), frame.script.clone());
    if script.is_stopped.get() {
        return Ok(Dynamic::UNIT);
    }
    let mut this = Dynamic::from(Someone(frame.actor));
    let engine = scripts.compiler.engine();
    enter(world, frame, || {
        let options = CallFnOptions::new().eval_ast(false).bind_this_ptr(&mut this);
        engine.call_fn_with_options(options, &mut Scope::new(), &script.ast, name, arguments)
    })
}

/// The same, for calls that nobody waits for. Problems are told.
pub(crate) fn run(world: &mut World, frame: Frame, name: &str, arguments: Vec<Dynamic>) {
    let (scripts, script) = (frame.scripts.clone(), frame.script.clone());
    if let Err(error) = call(world, frame, name, arguments) {
        // Trying again in every frame would freeze the game.
        let is_endless = matches!(innermost(&error), EvalAltResult::ErrorTooManyOperations(_));
        script.is_stopped.set(script.is_stopped.get() || is_endless);
        scripts.tell(script.explain(name, &error));
    }
}

pub(crate) fn innermost(error: &EvalAltResult) -> &EvalAltResult {
    match error {
        EvalAltResult::ErrorInFunctionCall(_, _, inner, _) => innermost(inner),
        error => error,
    }
}

impl Actor for ScriptActor {
    fn construct(&mut self, ctx: &mut Ctx) {
        if self.script.has("construct", 0)
            && let Err(error) = call(ctx.world, self.frame(ctx.actor), "construct", Vec::new())
        {
            self.problem = Some(self.script.explain("construct", &error));
        }
    }

    fn problem(&mut self) -> Option<String> {
        self.problem.take()
    }

    fn begin_play(&mut self, ctx: &mut Ctx) {
        self.event(ctx, "begin_play", Vec::new());
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        let name = if self.script.is_late { "late_tick" } else { "tick" };
        self.event(ctx, name, vec![Dynamic::from_float(FLOAT::from(dt))]);
    }

    fn tick_group(&self) -> TickGroup {
        if self.script.is_late { TickGroup::PostPhysics } else { TickGroup::PrePhysics }
    }

    fn runs_at_guests(&self) -> bool {
        self.script.runs_at_guests
    }

    fn player_input(&mut self, ctx: &mut Ctx, dt: f32) {
        self.event(ctx, "player_input", vec![Dynamic::from_float(FLOAT::from(dt))]);
    }

    fn begin_overlap(&mut self, ctx: &mut Ctx, other: ActorId) {
        self.event(ctx, "begin_overlap", vec![Dynamic::from(Someone(other))]);
    }

    fn end_overlap(&mut self, ctx: &mut Ctx, other: ActorId) {
        self.event(ctx, "end_overlap", vec![Dynamic::from(Someone(other))]);
    }

    fn animation_event(&mut self, ctx: &mut Ctx, event: &str) {
        self.event(ctx, "animation_event", vec![event.to_owned().into()]);
    }

    fn teleported(&mut self, ctx: &mut Ctx) {
        self.event(ctx, "teleported", Vec::new());
    }

    fn arrived(&mut self, ctx: &mut Ctx) {
        self.event(ctx, "arrived", Vec::new());
    }

    fn gave_up(&mut self, ctx: &mut Ctx) {
        self.event(ctx, "gave_up", Vec::new());
    }

    fn joint_broke(&mut self, ctx: &mut Ctx, joint: ActorId) {
        self.event(ctx, "joint_broke", vec![Dynamic::from(Someone(joint))]);
    }

    fn message(&mut self, ctx: &mut Ctx, name: &str, value: Option<&Value>) {
        let arguments: Vec<_> = value.map(from_value).into_iter().collect();
        if self.script.has(name, arguments.len()) {
            run(ctx.world, self.frame(ctx.actor), name, arguments);
        } else {
            self.scripts.tell(self.script.no_function(name, arguments.len()));
        }
    }

    fn end_play(&mut self, ctx: &mut Ctx) {
        self.event(ctx, "end_play", Vec::new());
    }

    fn content(&self) -> Vec<(&'static str, String)> {
        self.script.content.clone()
    }

    fn files_changed(&mut self, ctx: &mut Ctx) -> bool {
        let newest = match self.scripts.load(ctx.world.assets(), &self.script.file) {
            Ok(script) => script,
            // It goes on with the version before.
            Err(error) => {
                self.scripts.tell(error);
                return false;
            }
        };
        if Rc::ptr_eq(&newest, &self.script) {
            return false;
        }
        let mut state = newest.defaults.clone();
        for (name, value) in self.state.borrow().iter() {
            let (Some(new), Some(old)) = (state.get_mut(name), self.script.defaults.get(name)) else { continue };
            // What nobody has touched takes the value from the file.
            let is_untouched = matches!((to_value(value), to_value(old)), (Ok(value), Ok(old)) if value == old);
            if !is_untouched {
                if new.is_unit() {
                    *new = value.clone();
                } else if let Some(value) = fit(new, value.clone()) {
                    *new = value;
                }
            }
        }
        *self.state.borrow_mut() = state;
        self.script = newest;
        true
    }
}
