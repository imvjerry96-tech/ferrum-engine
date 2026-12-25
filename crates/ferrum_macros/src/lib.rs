//! `#[derive(Object)]`: the job Unreal Header Tool does for `UCLASS` and
//! `UPROPERTY`, done by an ordinary Rust derive at compile time.

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::{Attribute, Data, DeriveInput, Expr, ExprLit, Fields, Lit, LitStr, Meta, parse_macro_input};

/// Generates reflection for a struct. Fields marked `#[property]` can be read
/// and written by name, from level files, tools or the console:
///
/// ```ignore
/// #[derive(Object)]
/// struct Door {
///     /// Opening speed in degrees per second.
///     #[property(category = "Door", min = 0.0, max = 720.0)]
///     speed: f32,
///     /// Checked when a level is loaded.
///     #[property(asset = "mesh")]
///     knob: String,
///     /// Nothing else is accepted.
///     #[property(choices = "left right")]
///     side: Name,
///     /// How far it is open. Guests who play along have to know.
///     #[state]
///     angle: f32,
///     /// Has to be known when a saved game goes on, but not by guests.
///     #[saved]
///     has_creaked: bool,
/// }
/// ```
#[proc_macro_derive(Object, attributes(property, state, saved))]
pub fn derive_object(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(input).unwrap_or_else(syn::Error::into_compile_error).into()
}

fn expand(input: DeriveInput) -> syn::Result<TokenStream2> {
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new_spanned(&input.ident, "Object can only be derived for structs"));
    };
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(&input.generics, "Object classes cannot be generic"));
    }

    let ident = &input.ident;
    let class_name = ident.to_string();
    let class_doc = doc_text(&input.attrs);
    let mut properties = Vec::new();
    let mut packed = Vec::new();

    if let Fields::Named(fields) = &data.fields {
        for field in &fields.named {
            let marked = |mark: &str| field.attrs.iter().find(|attribute| attribute.path().is_ident(mark));
            let travels = marked("property").or(marked("state")).is_some();
            if !travels && marked("saved").is_none() {
                continue;
            }
            let field_ident = field.ident.as_ref().expect("named field");
            let ty = &field.ty;
            let name = field_ident.to_string();
            packed.push(quote! {
                ::ferrum_object::Field {
                    name: #name,
                    travels: #travels,
                    pack: |object, _, out| {
                        let this = object.downcast_ref::<#ident>().expect("field used on another class");
                        ::ferrum_object::Pack::pack(&this.#field_ident, out);
                    },
                    unpack: |object, _, input| {
                        let this = object.downcast_mut::<#ident>().expect("field used on another class");
                        ::ferrum_object::Pack::unpack(&mut this.#field_ident, input).is_some()
                    },
                    is_near: <#ty as ::ferrum_object::Pack>::is_near,
                }
            });
            let Some(attribute) = marked("property") else { continue };
            let options = PropertyOptions::parse(attribute)?;
            let doc = doc_text(&field.attrs);
            let category = options.category.unwrap_or_else(|| "Default".into());
            let min = number(options.min);
            let max = number(options.max);
            let asset = options.asset.unwrap_or_default();
            let choices = options.choices.unwrap_or_default();
            let choices = choices.split_whitespace();
            properties.push(quote! {
                ::ferrum_object::Property {
                    name: #name,
                    kind: <#ty as ::ferrum_object::PropertyType>::KIND,
                    category: #category,
                    doc: #doc,
                    min: #min,
                    max: #max,
                    asset: #asset,
                    choices: &[#(#choices),*],
                    get: |object, _| {
                        let this = object.downcast_ref::<#ident>().expect("property used on another class");
                        ::ferrum_object::PropertyType::to_value(&this.#field_ident)
                    },
                    set: |object, _, value| {
                        let this = object.downcast_mut::<#ident>().expect("property used on another class");
                        match <#ty as ::ferrum_object::PropertyType>::from_value(value) {
                            Some(value) => { this.#field_ident = value; true }
                            None => false,
                        }
                    },
                }
            });
        }
    }

    Ok(quote! {
        impl ::ferrum_object::StaticClass for #ident {
            fn static_class() -> &'static ::ferrum_object::Class {
                static CLASS: ::ferrum_object::Class = ::ferrum_object::Class {
                    name: #class_name,
                    doc: #class_doc,
                    properties: &[#(#properties),*],
                    fields: &[#(#packed),*],
                };
                &CLASS
            }
        }

        impl ::ferrum_object::Object for #ident {
            fn class(&self) -> &'static ::ferrum_object::Class {
                <Self as ::ferrum_object::StaticClass>::static_class()
            }
            fn as_any(&self) -> &dyn ::core::any::Any { self }
            fn as_any_mut(&mut self) -> &mut dyn ::core::any::Any { self }
        }
    })
}

#[derive(Default)]
struct PropertyOptions {
    category: Option<String>,
    min: Option<f64>,
    max: Option<f64>,
    asset: Option<String>,
    choices: Option<String>,
}

impl PropertyOptions {
    fn parse(attribute: &Attribute) -> syn::Result<Self> {
        let mut options = Self::default();
        if matches!(attribute.meta, Meta::Path(_)) {
            return Ok(options);
        }
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("category") {
                options.category = Some(meta.value()?.parse::<LitStr>()?.value());
            } else if meta.path.is_ident("asset") {
                options.asset = Some(meta.value()?.parse::<LitStr>()?.value());
            } else if meta.path.is_ident("choices") {
                options.choices = Some(meta.value()?.parse::<LitStr>()?.value());
            } else if meta.path.is_ident("min") {
                options.min = Some(parse_number(&meta.value()?.parse::<Expr>()?)?);
            } else if meta.path.is_ident("max") {
                options.max = Some(parse_number(&meta.value()?.parse::<Expr>()?)?);
            } else {
                return Err(meta.error("expected `category`, `min`, `max`, `asset` or `choices`"));
            }
            Ok(())
        })?;
        Ok(options)
    }
}

fn parse_number(expr: &Expr) -> syn::Result<f64> {
    match expr {
        Expr::Lit(ExprLit { lit: Lit::Float(v), .. }) => v.base10_parse(),
        Expr::Lit(ExprLit { lit: Lit::Int(v), .. }) => v.base10_parse(),
        Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Neg(_)) => Ok(-parse_number(&unary.expr)?),
        other => Err(syn::Error::new_spanned(other, "expected a number")),
    }
}

fn number(value: Option<f64>) -> TokenStream2 {
    match value {
        Some(value) => quote!(Some(#value)),
        None => quote!(None),
    }
}

fn doc_text(attributes: &[Attribute]) -> String {
    let lines: Vec<String> = attributes
        .iter()
        .filter_map(|attribute| match &attribute.meta {
            Meta::NameValue(meta) if meta.path.is_ident("doc") => match &meta.value {
                Expr::Lit(ExprLit { lit: Lit::Str(text), .. }) => Some(text.value().trim().to_owned()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    lines.join(" ")
}
