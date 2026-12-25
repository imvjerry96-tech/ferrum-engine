use std::fmt;

use ferrum_core::{LinearColor, Name, Rotator, Vec3};

/// A property value detached from its owner, as found in level files and tools.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    /// Any triple: a vector, a rotator (pitch, yaw, roll) or a colour (r, g, b).
    Vector(Vec3),
}

impl Default for Value {
    fn default() -> Self {
        Self::Bool(false)
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool(v) => write!(f, "{v}"),
            Self::Int(v) => write!(f, "{v}"),
            Self::Float(v) => write!(f, "{v}"),
            Self::Text(v) => write!(f, "{v:?}"),
            Self::Vector(v) => write!(f, "({}, {}, {})", v.x, v.y, v.z),
        }
    }
}

/// Types that can be used for a `#[property]` field.
pub trait PropertyType: Sized {
    const KIND: &'static str;
    fn to_value(&self) -> Value;
    /// `None` when the value has the wrong type for this property.
    fn from_value(value: &Value) -> Option<Self>;
}

impl PropertyType for bool {
    const KIND: &'static str = "bool";
    fn to_value(&self) -> Value {
        Value::Bool(*self)
    }
    fn from_value(value: &Value) -> Option<Self> {
        if let Value::Bool(v) = value { Some(*v) } else { None }
    }
}

impl PropertyType for f32 {
    const KIND: &'static str = "float";
    fn to_value(&self) -> Value {
        // Go through text so 0.1f32 is stored as 0.1 and not 0.10000000149.
        Value::Float(self.to_string().parse().unwrap_or(f64::from(*self)))
    }
    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::Float(v) => Some(*v as f32),
            Value::Int(v) => Some(*v as f32),
            _ => None,
        }
    }
}

impl PropertyType for i32 {
    const KIND: &'static str = "int";
    fn to_value(&self) -> Value {
        Value::Int(i64::from(*self))
    }
    fn from_value(value: &Value) -> Option<Self> {
        if let Value::Int(v) = value { i32::try_from(*v).ok() } else { None }
    }
}

impl PropertyType for String {
    const KIND: &'static str = "string";
    fn to_value(&self) -> Value {
        Value::Text(self.clone())
    }
    fn from_value(value: &Value) -> Option<Self> {
        if let Value::Text(v) = value { Some(v.clone()) } else { None }
    }
}

impl PropertyType for Name {
    const KIND: &'static str = "name";
    fn to_value(&self) -> Value {
        Value::Text(self.as_str().to_owned())
    }
    fn from_value(value: &Value) -> Option<Self> {
        if let Value::Text(v) = value { Some(Name::new(v)) } else { None }
    }
}

macro_rules! triple_property {
    ($ty:ty, $kind:literal, $to:expr, $from:expr) => {
        impl PropertyType for $ty {
            const KIND: &'static str = $kind;
            fn to_value(&self) -> Value {
                Value::Vector($to(*self))
            }
            fn from_value(value: &Value) -> Option<Self> {
                if let Value::Vector(v) = value { Some($from(*v)) } else { None }
            }
        }
    };
}

triple_property!(Vec3, "vector", |v: Vec3| v, |v: Vec3| v);
triple_property!(LinearColor, "color", LinearColor::to_vec3, LinearColor::from);
triple_property!(Rotator, "rotator", |r: Rotator| Vec3::new(r.pitch, r.yaw, r.roll), |v: Vec3| Rotator::new(
    v.x, v.y, v.z
));
