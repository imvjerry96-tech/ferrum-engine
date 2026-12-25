//! Everything that scripts can call and the values that they work with.
//!
//! Whatever is added here has to be described in `docs/scripts.md`. A test
//! looks after that.

use ferrum_core::{
    Link, Reader, Rotator, Transform, Vec3, Writer,
    math::{damp, turn_towards, wrap_degrees},
};
use ferrum_engine::{
    ActorId, ComponentId, Ctx, Datum, Goal, Path, Request, SoundId, TimerId, World,
    components::{CharacterMovement, Label, Particles, SkeletalMesh, Speaker},
};
use ferrum_object::Value;
use rhai::{Array, Dynamic, Engine, FLOAT, INT, ImmutableString, Map};

use crate::{
    actor::{ScriptActor, call},
    context::{Fallible, State, current, running, state_of_running, with_world},
};

/// Properties that every actor has.
pub(crate) const OWN: &[&str] = &[
    "location",
    "rotation",
    "scale",
    "velocity",
    "forward",
    "right",
    "up",
    "name",
    "class",
    "is_alive",
    "is_player",
    "is_falling",
    "is_walking",
    "visible",
    "wake_distance",
];

/// An actor, as scripts see it. It may be gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Someone(pub ActorId);

/// A part of an actor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part(pub ComponentId);

/// A sound that was started.
#[derive(Clone, Copy)]
struct Playing(SoundId);

/// Something that will happen later.
#[derive(Clone, Copy)]
struct Alarm(TimerId);

/// The first value of a property, with more to know about it.
#[derive(Clone)]
pub(crate) struct Marked {
    value: Dynamic,
    /// Of the content that it names.
    pub kind: &'static str,
    pub range: Option<(f64, f64)>,
}

impl Marked {
    /// Tells the value from what is known about it.
    pub fn strip(value: Dynamic) -> (Dynamic, Self) {
        match value.try_cast_result::<Self>() {
            Ok(marked) => (marked.value.clone(), marked),
            Err(value) => (value, Self { value: Dynamic::UNIT, kind: "", range: None }),
        }
    }
}

// ---- Values ----

pub(crate) fn from_value(value: &Value) -> Dynamic {
    match value {
        Value::Bool(value) => (*value).into(),
        Value::Int(value) => (*value).into(),
        Value::Float(value) => (*value).into(),
        Value::Text(value) => value.clone().into(),
        Value::Vector(value) => Dynamic::from(*value),
    }
}

pub(crate) fn to_value(value: &Dynamic) -> Fallible<Value> {
    if let Ok(value) = value.as_bool() {
        Ok(Value::Bool(value))
    } else if let Ok(value) = value.as_int() {
        Ok(Value::Int(value))
    } else if let Ok(value) = value.as_float() {
        Ok(Value::Float(value))
    } else if let Some(value) = value.read_lock::<Vec3>() {
        Ok(Value::Vector(*value))
    } else {
        text(value).map(Value::Text).map_err(|_| wrong("a number, a text, a vector, true or false", value))
    }
}

/// Turns a value into the kind of another one, if nothing is lost by that.
pub(crate) fn fit(like: &Dynamic, value: Dynamic) -> Option<Dynamic> {
    let (value, _) = Marked::strip(value);
    if like.is_float() {
        return number(&value).ok().map(|value| Dynamic::from_float(FLOAT::from(value)));
    }
    if like.is_int()
        && let Ok(whole) = value.as_float()
        && whole.fract() == 0.0
    {
        return Some(Dynamic::from_int(whole as INT));
    }
    (like.is_unit() || like.type_id() == value.type_id()).then_some(value)
}

/// Lists in lists in lists.
const MAX_DEPTH: usize = 8;

/// Writes a value down for other computers or for a saved game. For other
/// computers, actors, sounds and the like are left out, because there they are
/// something else.
pub(crate) fn pack(value: &Dynamic, out: &mut Writer) {
    if value.is_unit() {
        out.u8(0);
    } else if let Ok(value) = value.as_bool() {
        out.u8(1 + u8::from(value));
    } else if let Ok(value) = value.as_int() {
        out.u8(3);
        out.signed(value);
    } else if let Ok(value) = value.as_float() {
        out.u8(4);
        out.f64(value);
    } else if let Some(value) = value.read_lock::<Vec3>() {
        out.u8(5);
        value.to_array().iter().for_each(|number| out.f32(*number));
    } else if let Some(text) = value.read_lock::<ImmutableString>() {
        out.u8(6);
        out.text(&text);
    } else if let Some(list) = value.read_lock::<Array>() {
        out.u8(7);
        out.count(list.len() as u64);
        list.iter().for_each(|value| pack(value, out));
    } else if let Some(map) = value.read_lock::<Map>() {
        out.u8(8);
        out.count(map.len() as u64);
        for (name, value) in map.iter() {
            out.text(name);
            pack(value, out);
        }
    } else {
        // What becomes of the kind if nobody can say later on who is meant.
        let place = out.len();
        out.u8(9);
        let link = |out: &mut Writer, kind: u8, link: Link, bits: u64| {
            if out.link(link, bits) {
                out.bytes[place] = kind;
            }
        };
        if let Some(actor) = value.read_lock::<Someone>() {
            link(out, 10, Link::Actor, actor.0.to_bits());
        } else if let Some(part) = value.read_lock::<Part>() {
            link(out, 11, Link::Part, part.0.to_bits());
        } else if let Some(alarm) = value.read_lock::<Alarm>() {
            link(out, 12, Link::Timer, alarm.0.to_bits());
        } else if let Some(sound) = value.read_lock::<Playing>()
            && out.links.is_some()
        {
            out.bytes[place] = 13;
            out.count(sound.0.number());
        }
    }
}

/// `None` if the bytes make no sense, and `Some(None)` for what was left out.
pub(crate) fn unpack(input: &mut Reader, depth: usize) -> Option<Option<Dynamic>> {
    let inner = |input: &mut Reader| Some(unpack(input, depth + 1)?.unwrap_or(Dynamic::UNIT));
    Some(Some(match input.u8()? {
        0 => Dynamic::UNIT,
        1 => false.into(),
        2 => true.into(),
        3 => input.signed()?.into(),
        4 => input.f64()?.into(),
        5 => Dynamic::from(Vec3::new(input.f32()?, input.f32()?, input.f32()?)),
        6 => input.text()?.to_owned().into(),
        7 if depth < MAX_DEPTH => {
            let mut list = Array::new();
            for _ in 0..input.size()? {
                list.push(inner(input)?);
            }
            list.into()
        }
        8 if depth < MAX_DEPTH => {
            let mut map = Map::new();
            for _ in 0..input.size()? {
                let name = input.text()?.into();
                map.insert(name, inner(input)?);
            }
            map.into()
        }
        9 => return Some(None),
        10 => Dynamic::from(Someone(ActorId::from_bits(input.link(Link::Actor)?))),
        11 => Dynamic::from(Part(ComponentId::from_bits(input.link(Link::Part)?))),
        12 => Dynamic::from(Alarm(TimerId::from_bits(input.link(Link::Timer)?))),
        13 => Dynamic::from(Playing(SoundId::from_number(input.count()?))),
        _ => return None,
    }))
}

fn wrong(wanted: &str, value: &Dynamic) -> Box<rhai::EvalAltResult> {
    let given = match value.type_name() {
        "()" => "nothing".to_owned(),
        _ => format!("`{value}`"),
    };
    format!("this has to be {wanted}, not {given}").into()
}

fn number(value: &Dynamic) -> Fallible<f32> {
    let number = value.as_float().or_else(|_| value.as_int().map(|value| value as FLOAT));
    number.map(|value| value as f32).map_err(|_| wrong("a number", value))
}

fn vector(value: &Dynamic) -> Fallible<Vec3> {
    value.read_lock::<Vec3>().map(|value| *value).ok_or_else(|| wrong("a vector", value))
}

fn text(value: &Dynamic) -> Fallible<String> {
    if let Some(marked) = value.read_lock::<Marked>() {
        return text(&marked.value);
    }
    let text = value.read_lock::<ImmutableString>().map(|text| text.to_string());
    text.ok_or_else(|| wrong("a text", value))
}

fn to_rotator(v: Vec3) -> Rotator {
    Rotator::new(v.x, v.y, v.z)
}

fn from_rotator(r: Rotator) -> Vec3 {
    Vec3::new(r.pitch, r.yaw, r.roll)
}

fn list(ids: Vec<ActorId>) -> Array {
    ids.into_iter().map(|id| Dynamic::from(Someone(id))).collect()
}

fn maybe<T: rhai::Variant + Clone>(value: Option<T>) -> Dynamic {
    value.map_or(Dynamic::UNIT, Dynamic::from)
}

// ---- Actors ----

fn alive(world: &World, id: ActorId) -> Fallible<()> {
    if world.is_alive(id) || world.actor_class(id) != "(destroyed)" {
        Ok(())
    } else {
        Err("this actor is gone, ask for `is_alive` first".into())
    }
}

/// Lets a function use the world and an actor that has to be there.
fn with_actor<T>(actor: Someone, work: impl FnOnce(&mut World, ActorId) -> Fallible<T>) -> Fallible<T> {
    with_world(|world| {
        alive(world, actor.0)?;
        work(world, actor.0)
    })?
}

/// What a scripted actor remembers.
fn state_of(actor: ActorId) -> Option<State> {
    let other = || with_world(|world| Some(world.actor::<ScriptActor>(actor)?.frame(actor).state)).ok().flatten();
    state_of_running(actor).or_else(other)
}

fn names_of(world: &World, id: ActorId) -> String {
    let state = state_of_running(id).or_else(|| Some(world.actor::<ScriptActor>(id)?.frame(id).state));
    let remembered = state.iter().flat_map(|state| state.borrow().keys().map(ToString::to_string).collect::<Vec<_>>());
    let properties = world.property_paths(id).into_iter().filter(|path| !path.contains('.'));
    let parts = world.components_of(id).iter().map(|id| world.component_name(*id).to_owned());
    let mut names: Vec<String> = remembered.chain(properties).chain(parts).collect();
    names.sort();
    names.dedup();
    names.extend(OWN.iter().map(|name| (*name).to_owned()));
    names.join(", ")
}

/// Wakes the actor up if it sleeps, because it has no parts before that.
fn part_of(world: &mut World, id: ActorId, name: &str) -> Option<ComponentId> {
    if world.is_asleep(id) {
        world.wake_up(id);
    }
    world.component_named(id, name)
}

fn read(actor: &mut Someone, name: &str) -> Fallible<Dynamic> {
    if let Some(value) = state_of(actor.0).and_then(|state| state.borrow().get(name).cloned()) {
        return Ok(value);
    }
    with_actor(*actor, |world, id| {
        if let Some(value) = world.property(id, name) {
            Ok(from_value(&value))
        } else if let Some(part) = part_of(world, id, name) {
            Ok(Dynamic::from(Part(part)))
        } else {
            Err(format!("{} has no `{name}`; it has: {}", world.actor_class(id), names_of(world, id)).into())
        }
    })
}

fn write(actor: &mut Someone, name: &str, value: Dynamic) -> Fallible<()> {
    let (value, _) = Marked::strip(value);
    if let Some(state) = state_of(actor.0)
        && let Some(old) = state.borrow_mut().get_mut(name)
    {
        // Numbers with a fraction stay that way, or 1 / 2 would be 0.
        *old = if old.is_float() && value.is_int() { fit(old, value).expect("any number fits") } else { value };
        return Ok(());
    }
    with_actor(*actor, |world, id| {
        // This is what `this.Mesh.tint = …` does at the end.
        let part = value.read_lock::<Part>().map(|part| part.0);
        if part.is_some() && part == world.component_named(id, name) {
            return Ok(());
        }
        if world.property(id, name).is_none() {
            let (class, known) = (world.actor_class(id), names_of(world, id));
            return Err(
                format!("{class} has no `{name}`; it has: {known}. New ones start with `let` at the top").into()
            );
        }
        world.set_property(id, name, &to_value(&value)?).map_err(|error| error.to_string().into())
    })
}

fn place(actor: Someone, change: impl FnOnce(&mut Transform)) -> Fallible<()> {
    with_actor(actor, |world, id| {
        let mut transform = world.actor_transform(id);
        change(&mut transform);
        world.set_actor_transform(id, transform);
        Ok(())
    })
}

fn velocity(world: &World, id: ActorId) -> Vec3 {
    match world.find_component::<CharacterMovement>(id).and_then(|movement| world.component(movement)) {
        Some(movement) => movement.velocity(),
        None => world.actor_velocity(id),
    }
}

fn set_velocity(world: &mut World, id: ActorId, velocity: Vec3) {
    world.wake_up(id);
    match world.find_component::<CharacterMovement>(id).and_then(|movement| world.component_mut(movement)) {
        Some(movement) => movement.launch(velocity),
        None => world.set_actor_velocity(id, velocity),
    }
}

/// Lets a function use the part that makes an actor walk.
fn walker<T>(actor: Someone, work: impl FnOnce(&mut CharacterMovement) -> T) -> Fallible<T> {
    with_actor(actor, |world, id| {
        world.wake_up(id);
        let movement = world.find_component::<CharacterMovement>(id).and_then(|id| world.component_mut(id));
        movement.map(work).ok_or_else(|| "this needs a `CharacterMovement` part".into())
    })
}

/// The same for what the world does with somebody who can walk.
fn with_walker<T>(actor: Someone, work: impl FnOnce(&mut World, ActorId) -> T) -> Fallible<T> {
    walker(actor, |_| ())?;
    with_actor(actor, |world, id| Ok(work(world, id)))
}

fn goal(target: &Dynamic) -> Fallible<Goal> {
    match target.read_lock::<Someone>() {
        Some(someone) => Ok(Goal::Actor(someone.0)),
        None => vector(target).map(Goal::Place).map_err(|_| wrong("a place or an actor", target)),
    }
}

fn place_of(target: &Dynamic) -> Fallible<Vec3> {
    match goal(target)? {
        Goal::Actor(id) => with_actor(Someone(id), |world, id| Ok(world.actor_transform(id).translation)),
        Goal::Place(place) => Ok(place),
    }
}

fn walk_to(actor: Someone, target: &Dynamic, reach: Option<f32>) -> Fallible<()> {
    let goal = goal(target)?;
    with_walker(actor, |world, id| world.walk_to(id, goal, reach))
}

fn follow(actor: Someone, other: Someone, distance: f32) -> Fallible<()> {
    with_walker(actor, |world, id| world.follow(id, other.0, distance))
}

/// The way to somewhere, if there is one that leads all the way.
fn path_to(actor: Someone, target: &Dynamic) -> Fallible<Option<Path>> {
    let place = place_of(target)?;
    with_walker(actor, |world, id| world.find_path(id, place).filter(|path| path.is_whole))
}

fn sees(actor: Someone, other: Someone, angle: f32) -> Fallible<bool> {
    with_actor(actor, |world, id| Ok(world.sees(id, other.0, angle)))
}

/// Asks an actor for something. Scripts answer with what the function returns.
fn send(actor: Someone, name: &str, arguments: Vec<Dynamic>) -> Fallible<Dynamic> {
    let frame = match running(actor.0) {
        Some(frame) => Some(frame),
        None => with_actor(actor, |world, id| {
            world.wake_up(id);
            Ok(world.actor::<ScriptActor>(id).map(|actor| actor.frame(id)))
        })?,
    };
    let Some(frame) = frame else {
        let value = arguments.first().map(to_value).transpose()?;
        return with_actor(actor, |world, id| {
            world.send(id, name, value.as_ref());
            Ok(Dynamic::UNIT)
        });
    };
    let script = frame.script.clone();
    if !script.has(name, arguments.len()) {
        return Err(script.no_function(name, arguments.len()).into());
    }
    with_world(|world| call(world, frame, name, arguments))?.map_err(|error| script.explain(name, &error).into())
}

fn later(actor: Someone, seconds: &Dynamic, name: &str, is_repeated: bool) -> Fallible<Alarm> {
    let seconds = number(seconds)?;
    with_actor(actor, |world, id| Ok(Alarm(Ctx { world, actor: id }.send_later(seconds, is_repeated, name))))
}

/// What a map says about the place and the properties of something new.
struct Order {
    transform: Transform,
    name: String,
    parent: Option<ComponentId>,
    properties: Vec<(String, Value)>,
}

fn order(map: Map) -> Fallible<Order> {
    let mut order = Order { transform: Transform::IDENTITY, name: String::new(), parent: None, properties: Vec::new() };
    for (name, value) in map {
        let (value, _) = Marked::strip(value);
        let known = match name.as_str() {
            "location" => vector(&value).map(|location| order.transform.translation = location),
            "rotation" => vector(&value).map(|rotation| order.transform.rotation = to_rotator(rotation).to_quat()),
            "scale" => match number(&value) {
                Ok(scale) => {
                    order.transform.scale = Vec3::splat(scale);
                    Ok(())
                }
                Err(_) => vector(&value).map(|scale| order.transform.scale = scale),
            },
            "name" => text(&value).map(|name| order.name = name),
            "parent" => {
                let part = value.read_lock::<Part>().ok_or_else(|| wrong("a part", &value));
                part.map(|part| order.parent = Some(part.0))
            }
            _ => {
                if let Some(inner) = value.read_lock::<Map>() {
                    for (property, value) in inner.iter() {
                        order.properties.push((format!("{name}.{property}"), to_value(value)?));
                    }
                } else {
                    order.properties.push((name.to_string(), to_value(&value)?));
                }
                Ok(())
            }
        };
        known.map_err(|error| -> Box<rhai::EvalAltResult> { format!("`{name}`: {error}").into() })?;
    }
    Ok(order)
}

fn add(actor: Someone, class: &str, name: &str, map: Map) -> Fallible<Part> {
    let order = order(map)?;
    with_actor(actor, |world, id| {
        let part = world.add_component_of(id, class, name, order.parent, order.transform, &order.properties);
        part.map(Part).map_err(|error| error.to_string().into())
    })
}

fn spawn(class: &Dynamic, location: Vec3, map: Map) -> Fallible<Someone> {
    let (class, mut order) = (text(class)?, order(map)?);
    order.transform.translation = location;
    let new = with_world(|world| {
        let new = world.spawn_class(&class, &order.name, order.transform, &order.properties)?;
        world.forget_when_saving(new);
        Ok(new)
    })?;
    new.map(Someone).map_err(|error: ferrum_engine::SpawnError| error.to_string().into())
}

// ---- Parts ----

fn with_part<T>(part: Part, work: impl FnOnce(&mut World, ComponentId) -> Fallible<T>) -> Fallible<T> {
    with_world(|world| match world.component_owner(part.0) {
        Some(_) => work(world, part.0),
        None => Err("this part is gone, and so is its actor".into()),
    })?
}

fn read_part(part: &mut Part, name: &str) -> Fallible<Dynamic> {
    with_part(*part, |world, id| {
        world.component_property(id, name).map(|value| from_value(&value)).ok_or_else(|| {
            let class = world.component_class(id);
            let known: Vec<_> = class.iter().flat_map(|class| class.properties).map(|property| property.name).collect();
            let class = class.map_or("this part", |class| class.name);
            format!("{class} has no `{name}`; it has: location, rotation, scale, {}", known.join(", ")).into()
        })
    })
}

fn write_part(part: &mut Part, name: &str, value: Dynamic) -> Fallible<()> {
    let value = to_value(&value)?;
    with_part(*part, |world, id| {
        world.set_component_property(id, name, &value).map_err(|error| error.to_string().into())
    })
}

fn place_part(part: Part, change: impl FnOnce(&mut Transform)) -> Fallible<()> {
    with_part(part, |world, id| {
        let mut transform = world.relative_transform(id);
        change(&mut transform);
        world.set_relative_transform(id, transform);
        Ok(())
    })
}

/// Lets a function use a part of a certain class.
fn with_kind<T: ferrum_engine::Component + ferrum_object::StaticClass, R>(
    part: Part,
    work: impl FnOnce(&mut T) -> R,
) -> Fallible<R> {
    with_part(part, |world, id| {
        let given = world.component_class(id).map_or("", |class| class.name);
        let wanted = T::static_class().name;
        let part = world.component_mut::<T>(id.cast());
        part.map(work).ok_or_else(|| format!("only a `{wanted}` can do this, not a `{given}`").into())
    })
}

// ---- Numbers ----

/// Calculates with numbers or with vectors.
fn blend(values: &[&Dynamic], work: impl Fn(&[f32]) -> f32) -> Fallible<Dynamic> {
    if values.iter().any(|value| value.is::<Vec3>()) {
        let part = |axis: usize| -> Fallible<f32> {
            let numbers: Fallible<Vec<f32>> = values
                .iter()
                .map(|value| value.read_lock::<Vec3>().map(|v| v[axis]).map_or_else(|| number(value), Ok))
                .collect();
            Ok(work(&numbers?))
        };
        return Ok(Dynamic::from(Vec3::new(part(0)?, part(1)?, part(2)?)));
    }
    let numbers: Fallible<Vec<f32>> = values.iter().map(|value| number(value)).collect();
    Ok(Dynamic::from_float(FLOAT::from(work(&numbers?))))
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Adds everything to the language.
pub(crate) fn register(engine: &mut Engine) {
    engine
        .register_type_with_name::<Someone>("Actor")
        .register_type_with_name::<Part>("Part")
        .register_type_with_name::<Vec3>("Vec3")
        .register_type_with_name::<Playing>("Sound")
        .register_type_with_name::<Alarm>("Timer")
        .register_type_with_name::<Marked>("Property");
    register_vectors(engine);
    register_numbers(engine);
    register_marks(engine);
    register_actors(engine);
    register_errands(engine);
    register_parts(engine);
    register_world(engine);
    register_program(engine);
    register_saving(engine);
    engine.on_print(|text| match current() {
        Some(frame) => ferrum_core::note!("{}: {text}", frame.script.file),
        None => ferrum_core::note!("{text}"),
    });
    engine.on_debug(|text, _, position| match current() {
        Some(frame) => ferrum_core::note!("{}:{}: {text}", frame.script.file, position.line().unwrap_or(0)),
        None => ferrum_core::note!("{text}"),
    });
}

/// Gets the engine to know a name after a dot. What it stands for is found out
/// when it is used.
pub(crate) fn register_word(engine: &mut Engine, word: &str) {
    let names: [ImmutableString; 4] = std::array::from_fn(|_| word.into());
    let [get, set, get_part, set_part] = names;
    engine
        .register_get(word, move |actor: &mut Someone| read(actor, &get))
        .register_set(word, move |actor: &mut Someone, value: Dynamic| write(actor, &set, value));
    if !["world_location", "world_rotation", "joint_position"].contains(&word) {
        engine
            .register_get(word, move |part: &mut Part| read_part(part, &get_part))
            .register_set(word, move |part: &mut Part, value: Dynamic| write_part(part, &set_part, value));
    }
}

fn register_vectors(engine: &mut Engine) {
    fn make(x: &Dynamic, y: &Dynamic, z: &Dynamic) -> Fallible<Vec3> {
        Ok(Vec3::new(number(x)?, number(y)?, number(z)?))
    }
    for name in ["vec3", "rotator", "color"] {
        engine.register_fn(name, |x: Dynamic, y: Dynamic, z: Dynamic| make(&x, &y, &z));
    }
    // One kind of value for places, rotations and colours, just as in levels.
    for (names, axis) in [(["x", "pitch", "r"], 0), (["y", "yaw", "g"], 1), (["z", "roll", "b"], 2)] {
        for name in names {
            engine.register_get(name, move |v: &mut Vec3| FLOAT::from(v[axis]));
            engine.register_set(name, move |v: &mut Vec3, value: Dynamic| -> Fallible<()> {
                v[axis] = number(&value)?;
                Ok(())
            });
        }
    }
    engine
        .register_fn("+", |a: Vec3, b: Vec3| a + b)
        .register_fn("-", |a: Vec3, b: Vec3| a - b)
        .register_fn("*", |a: Vec3, b: Vec3| a * b)
        .register_fn("*", |a: Vec3, b: FLOAT| a * b as f32)
        .register_fn("*", |a: Vec3, b: INT| a * b as f32)
        .register_fn("*", |a: FLOAT, b: Vec3| a as f32 * b)
        .register_fn("*", |a: INT, b: Vec3| a as f32 * b)
        .register_fn("/", |a: Vec3, b: FLOAT| a / b as f32)
        .register_fn("/", |a: Vec3, b: INT| a / b as f32)
        .register_fn("-", |a: Vec3| -a)
        .register_fn("==", |a: Vec3, b: Vec3| a == b)
        .register_fn("!=", |a: Vec3, b: Vec3| a != b)
        .register_fn("length", |v: Vec3| FLOAT::from(v.length()))
        .register_fn("normalized", |v: Vec3| v.normalize_or_zero())
        .register_fn("dot", |a: Vec3, b: Vec3| FLOAT::from(a.dot(b)))
        .register_fn("cross", |a: Vec3, b: Vec3| a.cross(b))
        .register_fn("distance", |a: Vec3, b: Vec3| FLOAT::from(a.distance(b)))
        .register_fn("rotation_of", |direction: Vec3| from_rotator(Rotator::from_direction(direction)))
        .register_get("forward", |r: &mut Vec3| to_rotator(*r).forward())
        .register_get("right", |r: &mut Vec3| to_rotator(*r).right())
        .register_get("up", |r: &mut Vec3| to_rotator(*r).up())
        .register_fn("to_string", |v: &mut Vec3| format!("({}, {}, {})", v.x, v.y, v.z))
        .register_fn("to_debug", |v: &mut Vec3| format!("({}, {}, {})", v.x, v.y, v.z));
}

fn register_numbers(engine: &mut Engine) {
    engine
        .register_fn("lerp", |a: Dynamic, b: Dynamic, t: Dynamic| blend(&[&a, &b, &t], |v| v[0] + (v[1] - v[0]) * v[2]))
        .register_fn("clamp", |x: Dynamic, low: Dynamic, high: Dynamic| {
            blend(&[&x, &low, &high], |v| v[0].max(v[1]).min(v[2]))
        })
        .register_fn("damp", |now: Dynamic, target: Dynamic, speed: Dynamic, dt: Dynamic| {
            blend(&[&now, &target, &speed, &dt], |v| damp(v[0], v[1], v[2], v[3]))
        })
        .register_fn("smoothstep", |from: Dynamic, to: Dynamic, x: Dynamic| {
            blend(&[&from, &to, &x], |v| smoothstep(v[0], v[1], v[2]))
        })
        .register_fn("turn_towards", |now: Dynamic, target: Dynamic, step: Dynamic| {
            blend(&[&now, &target, &step], |v| turn_towards(v[0], v[1], v[2]))
        })
        .register_fn("wrap_degrees", |angle: Dynamic| blend(&[&angle], |v| wrap_degrees(v[0])))
        .register_fn("random", || with_world(|world| FLOAT::from(world.random())))
        .register_fn("random", |low: Dynamic, high: Dynamic| -> Fallible<FLOAT> {
            let (low, high) = (number(&low)?, number(&high)?);
            with_world(|world| FLOAT::from(low + (high - low) * world.random()))
        })
        .register_fn("pick", |list: Array| -> Fallible<Dynamic> {
            let chance = with_world(World::random)?;
            let index = (chance * list.len() as f32) as usize;
            list.get(index).cloned().ok_or_else(|| "there is nothing to pick from in an empty list".into())
        });
    // The language only has these for numbers with a fraction.
    for (name, work) in [
        ("sin", f64::sin as fn(f64) -> f64),
        ("cos", f64::cos),
        ("tan", f64::tan),
        ("sqrt", f64::sqrt),
        ("exp", f64::exp),
        ("floor", f64::floor),
        ("ceiling", f64::ceil),
        ("round", f64::round),
    ] {
        engine.register_fn(name, move |x: INT| work(x as FLOAT));
    }
}

/// Words for the first values of properties, that tell more about them.
fn register_marks(engine: &mut Engine) {
    for kind in ["mesh", "material", "motion", "clip", "effect", "terrain", "sound", "widget", "font", "level", "class"]
    {
        engine.register_fn(kind, move |name: ImmutableString| Marked { value: name.into(), kind, range: None });
    }
    engine.register_fn("limited", |value: Dynamic, low: Dynamic, high: Dynamic| -> Fallible<Marked> {
        let range = Some((f64::from(number(&low)?), f64::from(number(&high)?)));
        number(&value)?;
        Ok(Marked { value, kind: "", range })
    });
}

fn register_actors(engine: &mut Engine) {
    engine
        .register_get_set(
            "location",
            |actor: &mut Someone| with_actor(*actor, |world, id| Ok(world.actor_transform(id).translation)),
            |actor: &mut Someone, location: Vec3| place(*actor, |transform| transform.translation = location),
        )
        .register_get_set(
            "rotation",
            |actor: &mut Someone| with_actor(*actor, |world, id| Ok(from_rotator(world.actor_transform(id).rotator()))),
            |actor: &mut Someone, rotation: Vec3| {
                place(*actor, |transform| transform.rotation = to_rotator(rotation).to_quat())
            },
        )
        .register_get_set(
            "scale",
            |actor: &mut Someone| with_actor(*actor, |world, id| Ok(world.actor_transform(id).scale)),
            |actor: &mut Someone, scale: Vec3| place(*actor, |transform| transform.scale = scale),
        )
        .register_get_set(
            "velocity",
            |actor: &mut Someone| with_actor(*actor, |world, id| Ok(velocity(world, id))),
            |actor: &mut Someone, velocity: Vec3| {
                with_actor(*actor, |world, id| {
                    set_velocity(world, id, velocity);
                    Ok(())
                })
            },
        )
        .register_get_set(
            "visible",
            |actor: &mut Someone| with_actor(*actor, |world, id| Ok(world.is_visible(id))),
            |actor: &mut Someone, visible: bool| {
                with_actor(*actor, |world, id| {
                    world.set_visible(id, visible);
                    Ok(())
                })
            },
        )
        .register_get("forward", |actor: &mut Someone| {
            with_actor(*actor, |world, id| Ok(world.actor_transform(id).rotation * Vec3::X))
        })
        .register_get("right", |actor: &mut Someone| {
            with_actor(*actor, |world, id| Ok(world.actor_transform(id).rotation * Vec3::Y))
        })
        .register_get("up", |actor: &mut Someone| {
            with_actor(*actor, |world, id| Ok(world.actor_transform(id).rotation * Vec3::Z))
        })
        .register_get("name", |actor: &mut Someone| with_actor(*actor, |world, id| Ok(world.actor_name(id).to_owned())))
        .register_get("class", |actor: &mut Someone| {
            with_actor(*actor, |world, id| Ok(world.actor_class(id).to_owned()))
        })
        .register_get("is_alive", |actor: &mut Someone| with_world(|world| world.is_alive(actor.0)))
        .register_get("is_player", |actor: &mut Someone| with_world(|world| world.is_player(actor.0)))
        .register_fn("player_name", |actor: Someone| {
            with_world(|world| world.player_of(actor.0).map_or(String::new(), |player| player.name.clone()))
        })
        .register_get("is_falling", |actor: &mut Someone| walker(*actor, |walker| walker.is_falling()))
        .register_get("wake_distance", |actor: &mut Someone| {
            with_actor(*actor, |world, id| Ok(FLOAT::from(world.reach(id).unwrap_or(f32::INFINITY))))
        })
        .register_set("wake_distance", |actor: &mut Someone, reach: Dynamic| {
            let reach = number(&reach)?;
            with_actor(*actor, |world, id| {
                world.set_reach(id, Some(reach));
                Ok(())
            })
        })
        .register_indexer_get(read)
        .register_indexer_set(write)
        .register_fn("==", |a: Someone, b: Someone| a == b)
        .register_fn("!=", |a: Someone, b: Someone| a != b)
        .register_fn("to_string", |actor: &mut Someone| with_world(|world| world.actor_name(actor.0).to_owned()))
        .register_fn("to_debug", |actor: &mut Someone| with_world(|world| world.actor_name(actor.0).to_owned()))
        .register_fn("add", |actor: Someone, class: &str, name: &str| add(actor, class, name, Map::new()))
        .register_fn("add", |actor: Someone, class: &str, name: &str, map: Map| add(actor, class, name, map))
        .register_fn("destroy", |actor: Someone| with_world(|world| world.destroy(actor.0)))
        .register_fn("teleport", |actor: Someone, location: Vec3| {
            with_actor(actor, |world, id| {
                let transform = Transform { translation: location, ..world.actor_transform(id) };
                world.teleport(id, transform);
                Ok(())
            })
        })
        .register_fn("teleport", |actor: Someone, location: Vec3, rotation: Vec3| {
            with_actor(actor, |world, id| {
                let transform = Transform { translation: location, ..world.actor_transform(id) };
                world.teleport(id, transform.with_rotation(to_rotator(rotation)));
                Ok(())
            })
        })
        .register_fn("distance", |a: Someone, b: Someone| -> Fallible<FLOAT> {
            let place = |actor| with_actor(actor, |world, id| Ok(world.actor_transform(id).translation));
            Ok(FLOAT::from(place(a)?.distance(place(b)?)))
        })
        .register_fn("distance", |actor: Someone, place: Vec3| {
            with_actor(actor, |world, id| Ok(FLOAT::from(world.actor_transform(id).translation.distance(place))))
        })
        .register_fn("send", |actor: Someone, name: &str| send(actor, name, Vec::new()))
        .register_fn("send", |actor: Someone, name: &str, a: Dynamic| send(actor, name, vec![a]))
        .register_fn("send", |actor: Someone, name: &str, a: Dynamic, b: Dynamic| send(actor, name, vec![a, b]))
        .register_fn("after", |actor: Someone, seconds: Dynamic, name: &str| later(actor, &seconds, name, false))
        .register_fn("every", |actor: Someone, seconds: Dynamic, name: &str| later(actor, &seconds, name, true))
        .register_fn("stop", |timer: Alarm| {
            with_world(|world| Ctx { world, actor: ActorId::default() }.clear_timer(timer.0))
        })
        .register_fn("move", |actor: Someone, direction: Vec3| walker(actor, |walker| walker.add_input(direction)))
        .register_fn("jump", |actor: Someone| walker(actor, CharacterMovement::jump))
        .register_fn("possess", |actor: Someone| {
            with_actor(actor, |world, id| {
                world.possess(id);
                Ok(())
            })
        })
        .register_fn("push", |actor: Someone, impulse: Vec3| {
            with_actor(actor, |world, id| {
                world.push_actor(id, impulse);
                Ok(())
            })
        })
        .register_fn("push", |actor: Someone, impulse: Vec3, place: Vec3| {
            with_actor(actor, |world, id| {
                world.push_actor_at(id, impulse, Some(place));
                Ok(())
            })
        });
}

/// Actors that find their way.
fn register_errands(engine: &mut Engine) {
    engine
        .register_fn("walk_to", |actor: Someone, target: Dynamic| walk_to(actor, &target, None))
        .register_fn("walk_to", |actor: Someone, target: Dynamic, reach: Dynamic| {
            walk_to(actor, &target, Some(number(&reach)?))
        })
        .register_fn("follow", |actor: Someone, other: Someone| follow(actor, other, 200.0))
        .register_fn("follow", |actor: Someone, other: Someone, distance: Dynamic| {
            follow(actor, other, number(&distance)?)
        })
        .register_fn("stop_walking", |actor: Someone| with_world(|world| world.stop_walking(actor.0)))
        .register_get("is_walking", |actor: &mut Someone| with_world(|world| world.is_walking(actor.0)))
        .register_fn("path_to", |actor: Someone, target: Dynamic| -> Fallible<Dynamic> {
            let path = path_to(actor, &target)?;
            Ok(maybe(path.map(|path| path.points.into_iter().map(Dynamic::from).collect::<Array>())))
        })
        .register_fn("can_reach", |actor: Someone, target: Dynamic| -> Fallible<bool> {
            Ok(path_to(actor, &target)?.is_some())
        })
        .register_fn("random_place", |actor: Someone, reach: Dynamic| -> Fallible<Dynamic> {
            let reach = number(&reach)?;
            with_walker(actor, |world, id| maybe(world.random_place(id, reach)))
        })
        .register_fn("place_away_from", |actor: Someone, danger: Dynamic, reach: Dynamic| -> Fallible<Dynamic> {
            let (danger, reach) = (place_of(&danger)?, number(&reach)?);
            with_walker(actor, |world, id| maybe(world.place_away_from(id, danger, reach, None)))
        })
        .register_fn(
            "place_away_from",
            |actor: Someone, danger: Dynamic, reach: Dynamic, home: Dynamic, most: Dynamic| -> Fallible<Dynamic> {
                let (danger, reach) = (place_of(&danger)?, number(&reach)?);
                let home = Some((place_of(&home)?, number(&most)?));
                with_walker(actor, |world, id| maybe(world.place_away_from(id, danger, reach, home)))
            },
        )
        .register_fn("sees", |actor: Someone, other: Someone| sees(actor, other, 360.0))
        .register_fn("sees", |actor: Someone, other: Someone, angle: Dynamic| sees(actor, other, number(&angle)?));
}

fn register_parts(engine: &mut Engine) {
    engine
        .register_get_set(
            "location",
            |part: &mut Part| with_part(*part, |world, id| Ok(world.relative_transform(id).translation)),
            |part: &mut Part, location: Vec3| place_part(*part, |transform| transform.translation = location),
        )
        .register_get_set(
            "rotation",
            |part: &mut Part| with_part(*part, |world, id| Ok(from_rotator(world.relative_transform(id).rotator()))),
            |part: &mut Part, rotation: Vec3| {
                place_part(*part, |transform| transform.rotation = to_rotator(rotation).to_quat())
            },
        )
        .register_get_set(
            "scale",
            |part: &mut Part| with_part(*part, |world, id| Ok(world.relative_transform(id).scale)),
            |part: &mut Part, scale: Vec3| place_part(*part, |transform| transform.scale = scale),
        )
        .register_get_set(
            "world_location",
            |part: &mut Part| with_part(*part, |world, id| Ok(world.component_transform(id).translation)),
            |part: &mut Part, location: Vec3| {
                with_part(*part, |world, id| {
                    let transform = Transform { translation: location, ..world.component_transform(id) };
                    world.place_component(id, transform);
                    Ok(())
                })
            },
        )
        .register_get_set(
            "world_rotation",
            |part: &mut Part| with_part(*part, |world, id| Ok(from_rotator(world.component_transform(id).rotator()))),
            |part: &mut Part, rotation: Vec3| {
                with_part(*part, |world, id| {
                    let transform = world.component_transform(id).with_rotation(to_rotator(rotation));
                    world.place_component(id, transform);
                    Ok(())
                })
            },
        )
        .register_get("joint_position", |part: &mut Part| {
            with_part(*part, |world, id| Ok(maybe(world.joint_position(id).map(FLOAT::from))))
        })
        .register_indexer_get(read_part)
        .register_indexer_set(write_part)
        .register_fn("==", |a: Part, b: Part| a == b)
        .register_fn("!=", |a: Part, b: Part| a != b)
        .register_fn("restart", |part: Part| {
            with_part(part, |world, id| {
                if let Some(particles) = world.component_mut::<Particles>(id.cast()) {
                    particles.restart();
                } else if let Some(speaker) = world.component_mut::<Speaker>(id.cast()) {
                    speaker.restart();
                } else {
                    return Err("only `Particles` and a `Speaker` can be started again".into());
                }
                Ok(())
            })
        })
        .register_fn("play", |part: Part, clip: &str| {
            with_kind(part, |mesh: &mut SkeletalMesh| mesh.play(clip, None, 0.15))
        })
        .register_fn("play", |part: Part, clip: &str, joint: &str, over: Dynamic| -> Fallible<()> {
            let (over, joint) = (number(&over)?, Some(joint).filter(|joint| !joint.is_empty()));
            with_kind(part, |mesh: &mut SkeletalMesh| mesh.play(clip, joint, over))
        })
        .register_fn("turn", |part: Part, joint: &str, rotation: Vec3| {
            with_kind(part, |mesh: &mut SkeletalMesh| mesh.turn(joint, to_rotator(rotation)))
        })
        .register_fn("motion_state", |part: Part| with_kind(part, |mesh: &mut SkeletalMesh| mesh.state().to_owned()))
        .register_fn("set", |part: Part, name: &str, value: Dynamic| -> Fallible<()> {
            if with_part(part, |world, id| Ok(world.component::<Label>(id.cast()).is_some()))? {
                let value = datum(&value)?;
                return with_kind(part, |label: &mut Label| drop(label.values.insert(name.to_owned(), value)));
            }
            let value = number(&value)?;
            with_kind(part, |mesh: &mut SkeletalMesh| mesh.set(name, value))
        });
}

fn play(world: &mut World, sound: &str, place: impl FnOnce(&mut World, &str) -> SoundId) -> Playing {
    Playing(place(world, sound))
}

fn register_world(engine: &mut Engine) {
    engine
        .register_fn("time", || with_world(|world| world.time()))
        .register_fn("player", || {
            let asks = current().map(|frame| frame.actor);
            with_world(|world| {
                let pawn = match asks {
                    // The code of a pawn is about its own player.
                    Some(actor) if !world.is_player(actor) => {
                        world.nearest_pawn(world.actor_transform(actor).translation)
                    }
                    _ => world.player.pawn,
                };
                maybe(pawn.map(Someone))
            })
        })
        .register_fn("players", || with_world(|world| list(world.pawns())))
        .register_fn("is_guest", || with_world(|world| world.part() == ferrum_engine::Part::Guest))
        .register_fn("actor", |name: &str| with_world(|world| maybe(world.find_actor(name).map(Someone))))
        .register_fn("actors", || with_world(|world| list(world.actor_ids())))
        .register_fn("actors", |class: Dynamic| -> Fallible<Array> { Ok(list(of_class(&class)?)) })
        .register_fn("count", |class: Dynamic| -> Fallible<INT> { Ok(of_class(&class)?.len() as INT) })
        .register_fn("nearest", |class: Dynamic, place: Vec3| -> Fallible<Dynamic> {
            let all = of_class(&class)?;
            with_world(|world| {
                let far = |id: &ActorId| world.actor_transform(*id).translation.distance_squared(place);
                maybe(all.into_iter().min_by(|a, b| far(a).total_cmp(&far(b))).map(Someone))
            })
        })
        .register_fn("spawn", |class: Dynamic, location: Vec3| spawn(&class, location, Map::new()))
        .register_fn("spawn", |class: Dynamic, location: Vec3, map: Map| spawn(&class, location, map))
        .register_fn("spawn_effect", |effect: Dynamic, location: Vec3| -> Fallible<Someone> {
            let effect = text(&effect)?;
            with_world(|world| Someone(world.spawn_effect(&effect, Transform::at(location))))
        })
        .register_fn("spawn_effect", |effect: Dynamic, location: Vec3, rotation: Vec3| -> Fallible<Someone> {
            let effect = text(&effect)?;
            let place = Transform::at(location).with_rotation(to_rotator(rotation));
            with_world(|world| Someone(world.spawn_effect(&effect, place)))
        })
        .register_fn("trace", |from: Vec3, to: Vec3| {
            let ignored = current().map(|frame| frame.actor.to_bits());
            with_world(|world| {
                let Some(hit) = world.physics.line_trace(from, to, ignored) else { return Dynamic::UNIT };
                let mut found = Map::new();
                found.insert("location".into(), Dynamic::from(hit.point));
                found.insert("normal".into(), Dynamic::from(hit.normal));
                found.insert("distance".into(), Dynamic::from_float(FLOAT::from(hit.distance)));
                found.insert("actor".into(), Dynamic::from(Someone(ActorId::from_bits(hit.owner))));
                found.insert("surface".into(), world.surface_at(&hit).as_str().into());
                found.into()
            })
        })
        .register_fn("ground", |place: Vec3| {
            with_world(|world| maybe(world.ground_at(place.x, place.y).map(|(height, _)| FLOAT::from(height))))
        })
        .register_fn("play_sound", |sound: Dynamic, place: Vec3| -> Fallible<Playing> {
            let sound = text(&sound)?;
            with_world(|world| play(world, &sound, |world, sound| world.play_sound(sound, place)))
        })
        .register_fn("play_sound", |actor: Someone, sound: Dynamic| -> Fallible<Playing> {
            let sound = text(&sound)?;
            with_actor(actor, |world, id| {
                let root = world.root_component(id);
                Ok(play(world, &sound, |world, sound| world.play_sound_on(sound, root)))
            })
        })
        .register_fn("play_sound", |part: Part, sound: Dynamic| -> Fallible<Playing> {
            let sound = text(&sound)?;
            with_part(part, |world, id| Ok(play(world, &sound, |world, sound| world.play_sound_on(sound, id))))
        })
        .register_fn("play_sound_everywhere", |sound: Dynamic| -> Fallible<Playing> {
            let sound = text(&sound)?;
            with_world(|world| play(world, &sound, World::play_sound_everywhere))
        })
        .register_fn("stop", |sound: Playing| with_world(|world| world.stop_sound(sound.0)))
        .register_get("is_playing", |sound: &mut Playing| with_world(|world| world.sound_mut(sound.0).is_some()))
        .register_get("volume", |sound: &mut Playing| {
            with_world(|world| world.sound_mut(sound.0).map_or(0.0, |sound| FLOAT::from(sound.volume)))
        })
        .register_set("volume", |sound: &mut Playing, volume: Dynamic| -> Fallible<()> {
            let volume = number(&volume)?;
            with_world(|world| world.sound_mut(sound.0).into_iter().for_each(|sound| sound.volume = volume))
        })
        .register_get("pitch", |sound: &mut Playing| {
            with_world(|world| world.sound_mut(sound.0).map_or(1.0, |sound| FLOAT::from(sound.pitch)))
        })
        .register_set("pitch", |sound: &mut Playing, pitch: Dynamic| -> Fallible<()> {
            let pitch = number(&pitch)?;
            with_world(|world| world.sound_mut(sound.0).into_iter().for_each(|sound| sound.pitch = pitch))
        })
        .register_fn("play_music", |song: Dynamic| -> Fallible<()> {
            let song = text(&song)?;
            with_world(|world| world.music.song = song.as_str().into())
        })
        .register_fn("music_intensity", |intensity: Dynamic| -> Fallible<()> {
            let intensity = number(&intensity)?.clamp(0.0, 1.0);
            with_world(|world| world.music.intensity = intensity)
        });
}

fn of_class(class: &Dynamic) -> Fallible<Vec<ActorId>> {
    let class = text(class)?;
    with_world(|world| world.actors_of_class(&class))
}

fn datum(value: &Dynamic) -> Fallible<Datum> {
    Ok(match to_value(value)? {
        Value::Bool(value) => value.into(),
        Value::Int(value) => (value as f32).into(),
        Value::Float(value) => (value as f32).into(),
        Value::Text(value) => value.as_str().into(),
        Value::Vector(_) => return Err(wrong("a number, a text, true or false", value)),
    })
}

/// What an action does right now. A name that nothing is bound to is a mistake.
fn action(name: &str) -> Fallible<ferrum_engine::ActionState> {
    with_world(|world| {
        let mut known: Vec<_> = world.input.actions().collect();
        if known.is_empty() || known.iter().any(|known| known.eq_ignore_ascii_case(name)) {
            return Ok(world.input.action(name));
        }
        known.sort_unstable();
        known.dedup();
        Err(format!("there is no action `{name}`; there are: {}", known.join(", ")).into())
    })?
}

/// A value of the interface.
fn shown(world: &World, name: &str) -> Dynamic {
    match world.ui.get(name) {
        Some(Datum::Bool(value)) => (*value).into(),
        Some(Datum::Number(value)) => Dynamic::from_float(FLOAT::from(*value)),
        Some(Datum::Text(value)) => value.clone().into(),
        None => Dynamic::UNIT,
    }
}

/// What is only for the player who controls an actor.
fn for_player<T>(actor: Someone, work: impl FnOnce(&mut World) -> T) -> Fallible<T> {
    with_actor(actor, |world, id| {
        if !world.is_player(id) {
            return Err(format!("{} is no player", world.actor_name(id)).into());
        }
        Ok(world.as_player(id, work))
    })
}

fn register_program(engine: &mut Engine) {
    engine
        .register_fn("pressed", |name: &str| action(name).map(|action| action.started))
        .register_fn("held", |name: &str| action(name).map(|action| action.active))
        .register_fn("released", |name: &str| action(name).map(|action| action.completed))
        .register_fn("axis", |name: &str| action(name).map(|action| action.value.extend(0.0)))
        .register_fn("view", || {
            with_world(|world| {
                let view = world.camera_view();
                let mut found = Map::new();
                found.insert("location".into(), Dynamic::from(view.location));
                found.insert("rotation".into(), Dynamic::from(from_rotator(view.rotation)));
                found.insert("field_of_view".into(), Dynamic::from_float(FLOAT::from(view.field_of_view)));
                found
            })
        })
        .register_fn("aim", || with_world(|world| from_rotator(world.player.control_rotation)))
        .register_fn("set_aim", |rotation: Vec3| {
            with_world(|world| world.player.control_rotation = to_rotator(rotation))
        })
        .register_fn("turn_aim", |yaw: Dynamic, pitch: Dynamic| -> Fallible<()> {
            let (yaw, pitch) = (number(&yaw)?, number(&pitch)?);
            with_world(|world| world.player.add_look(yaw, pitch))
        })
        .register_fn("ui_show", |widget: Dynamic| -> Fallible<()> {
            let widget = text(&widget)?;
            with_world(|world| world.ui.show(&widget))
        })
        .register_fn("ui_hide", |widget: Dynamic| -> Fallible<()> {
            let widget = text(&widget)?;
            with_world(|world| world.ui.hide(&widget))
        })
        .register_fn("ui_set", |name: &str, value: Dynamic| -> Fallible<()> {
            let value = datum(&value)?;
            with_world(|world| world.ui.set(name, value))
        })
        .register_fn("ui_get", |name: &str| with_world(|world| shown(world, name)))
        .register_fn("ui_called", |name: &str| with_world(|world| world.ui.called(name)))
        .register_fn("ui_show", |actor: Someone, widget: Dynamic| -> Fallible<()> {
            let widget = text(&widget)?;
            for_player(actor, |world| world.ui.show(&widget))
        })
        .register_fn("ui_hide", |actor: Someone, widget: Dynamic| -> Fallible<()> {
            let widget = text(&widget)?;
            for_player(actor, |world| world.ui.hide(&widget))
        })
        .register_fn("ui_set", |actor: Someone, name: &str, value: Dynamic| -> Fallible<()> {
            let value = datum(&value)?;
            for_player(actor, |world| world.ui.set(name, value))
        })
        .register_fn("ui_get", |actor: Someone, name: &str| for_player(actor, |world| shown(world, name)))
        .register_fn("ui_called", |actor: Someone, name: &str| for_player(actor, |world| world.ui.called(name)))
        .register_fn("open_level", |level: Dynamic| -> Fallible<()> {
            let level = text(&level)?;
            with_world(|world| world.ui.request(Request::Open(level)))
        })
        .register_fn("restart_level", || with_world(|world| world.ui.request(Request::Restart)))
        .register_fn("quit", || with_world(|world| world.ui.request(Request::Quit)));
}

fn register_saving(engine: &mut Engine) {
    engine
        .register_fn("save_game", |name: &str| with_world(|world| world.ui.request(Request::Save(name.to_owned()))))
        .register_fn("load_game", |name: &str| with_world(|world| world.ui.request(Request::Load(name.to_owned()))))
        .register_fn("delete_saved_game", |name: &str| {
            with_world(|world| world.ui.request(Request::Forget(name.to_owned())))
        })
        .register_fn("has_saved_game", |name: &str| {
            with_world(|world| world.ui.get(&format!("engine.saves.{name}")).is_some())
        })
        .register_fn("remember", |name: &str, value: Dynamic| -> Fallible<()> {
            let value = datum(&value)?;
            with_world(|world| world.ui.set(&format!("saved.{name}"), value))
        })
        .register_fn("recall", |name: &str| with_world(|world| shown(world, &format!("saved.{name}"))))
        .register_fn("recall", |name: &str, otherwise: Dynamic| -> Fallible<Dynamic> {
            let value = with_world(|world| shown(world, &format!("saved.{name}")))?;
            Ok(if value.is_unit() { otherwise } else { value })
        })
        .register_fn("forget", |name: &str| with_world(|world| world.ui.unset(&format!("saved.{name}"))));
}
