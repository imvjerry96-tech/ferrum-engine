//! Lets a text file say `Tree(height: 900)` where the code has a variant
//! `Tree(Tree)` around a struct of its own, without a second pair of brackets.

use std::{fmt, marker::PhantomData};

use serde::{
    Deserialize, Deserializer,
    de::{
        DeserializeSeed, EnumAccess, IntoDeserializer, MapAccess, VariantAccess, Visitor,
        value::{EnumAccessDeserializer, MapAccessDeserializer},
    },
};

/// The name of a variant with everything that follows it.
pub(crate) struct Named<V>(String, V);

impl<'de, V: VariantAccess<'de>> Named<V> {
    pub fn name(&self) -> &str {
        &self.0
    }

    /// Reads the fields of a struct right after the name.
    pub fn fields<T: Deserialize<'de>>(self) -> Result<T, V::Error> {
        self.1.struct_variant(&[], Fields(PhantomData))
    }

    /// For variants that need no special care.
    pub fn rest(self) -> EnumAccessDeserializer<Self> {
        EnumAccessDeserializer::new(self)
    }
}

impl<'de, V: VariantAccess<'de>> EnumAccess<'de> for Named<V> {
    type Error = V::Error;
    type Variant = V;

    fn variant_seed<S: DeserializeSeed<'de>>(self, seed: S) -> Result<(S::Value, V), V::Error> {
        Ok((seed.deserialize(self.0.into_deserializer())?, self.1))
    }
}

/// Implements `Deserialize` for an enum that derives it with `remote = "Self"`.
macro_rules! inline_variants {
    ($Enum:ident: $($Variant:ident),+) => {
        impl<'de> serde::Deserialize<'de> for $Enum {
            fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
                struct Reader;
                impl<'de> serde::de::Visitor<'de> for Reader {
                    type Value = $Enum;

                    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                        f.write_str(stringify!($Enum))
                    }

                    fn visit_enum<A: serde::de::EnumAccess<'de>>(self, access: A) -> Result<$Enum, A::Error> {
                        let named = crate::inline::read_name(access)?;
                        match named.name() {
                            $(stringify!($Variant) => named.fields().map($Enum::$Variant),)+
                            _ => $Enum::deserialize(named.rest()),
                        }
                    }
                }
                from.deserialize_enum(stringify!($Enum), &[], Reader)
            }
        }
    };
}
pub(crate) use inline_variants;

pub(crate) fn read_name<'de, A: EnumAccess<'de>>(access: A) -> Result<Named<A::Variant>, A::Error> {
    let (name, variant) = access.variant_seed(Word)?;
    Ok(Named(name, variant))
}

struct Word;

impl<'de> DeserializeSeed<'de> for Word {
    type Value = String;

    fn deserialize<D: Deserializer<'de>>(self, from: D) -> Result<String, D::Error> {
        from.deserialize_identifier(self)
    }
}

impl Visitor<'_> for Word {
    type Value = String;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a name")
    }

    fn visit_str<E>(self, name: &str) -> Result<String, E> {
        Ok(name.to_owned())
    }
}

struct Fields<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for Fields<T> {
    type Value = T;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("fields with their names")
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
        T::deserialize(MapAccessDeserializer::new(map))
    }
}
