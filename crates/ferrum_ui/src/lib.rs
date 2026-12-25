//! Menus, bars and hints: what Unreal's Slate and UMG do.
//!
//! Widgets are text files, see [`ferrum_asset::widget`]. The game shows and
//! hides them, gives them values, and asks which buttons were pressed:
//!
//! ```
//! # use ferrum_asset::Assets;
//! # let file = r#"(kind: Menu, root: (name: "go", text: "{coins} coins", press: [Call("spend")]))"#;
//! # let assets = Assets::from_texts(&[("ui/shop.ron", file)]);
//! let mut ui = ferrum_ui::Ui::default();
//! ui.show("ui/shop.ron");
//! ui.set("coins", 12.0);
//! ui.update(&assets, 1.0 / 60.0);
//! assert_eq!(ui.boxes()[0].text, "12 coins");
//!
//! ui.click("go");
//! assert!(ui.called("spend"));
//! ```
//!
//! None of this needs a window or a graphics card.

pub mod draw;
mod fonts;
mod input;
mod layout;
mod look;
mod paint;
mod pictures;
mod ui;
mod words;

pub use draw::DrawList;
pub use ferrum_asset::widget::Datum;
pub use fonts::DEFAULT as DEFAULT_FONT;
pub use input::Event;
pub use layout::Rect;
pub use ui::{BoxInfo, News, Part, Request, Ui};
pub use words::Data;
