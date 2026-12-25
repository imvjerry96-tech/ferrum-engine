//! Uses widgets the way a player and a game do, without a window.

use ferrum_asset::{Assets, widget::Datum};
use ferrum_core::{Name, Vec2, vec2};
use ferrum_ui::{BoxInfo, Data, Event, Request, Ui, draw};

const FRAME: f32 = 1.0 / 60.0;

/// Buttons all over the place, and something to change.
const MENU: &str = r##"(
    kind: Menu,
    pauses: true,
    back: [Call("back")],
    styles: {
        "button": (padding: (20, 10), background: "#203040", radius: 8, ease: 0.05, hover: (background: "#ffffff")),
    },
    root: (layout: Column, padding: 40, gap: 20, children: [
        (layout: Row, gap: 20, children: [
            (name: "play", style: "button", text: "Play", focus: true, press: [Hide, Call("play")]),
            (name: "shop", style: "button", text: "Shop", press: [Show("ui/shop.ron")]),
        ]),
        (name: "volume", slider: (value: "volume", step: 0.1), width: 420, height: 40, padding: (10, 0), children: [
            (name: "filled", width: "share * 100 %", height: "fill", background: "#ffcc44", ease: 0),
        ]),
        (name: "rays", toggle: "rays", width: 40, height: 40),
        (name: "size", text: "{choice}", choice: (value: "size", options: [(1, "small"), (2, "large"), ("x", "own")])),
        (name: "locked", style: "button", text: "Locked", enabled: 0, press: [Quit]),
        (name: "leave", style: "button", text: "Leave", key: "Q", press: [Set("left", true), Restart, Quit]),
    ]),
)"##;

const SHOP: &str = r#"(
    kind: Menu, order: 1, back: [Hide],
    root: (width: 300, height: 200, at: (0.5, 0.5), press: [Call("bought")], name: "buy", text: "Buy"),
)"#;

const BAR: &str = r#"(root: (layout: Row, gap: 8, children: [
    (repeat: "lamps", name: "lamp", width: 30, height: 30, visible: "i < lit"),
    (text: "{lit} of {lamps}"),
]))"#;

struct Test {
    ui: Ui,
    assets: Assets,
}

impl Test {
    fn new(files: &[(&str, &str)]) -> Self {
        let mut all = vec![("ui/menu.ron", MENU), ("ui/shop.ron", SHOP), ("ui/bar.ron", BAR)];
        all.extend(files);
        let mut test = Self { ui: Ui::default(), assets: Assets::from_texts(&all) };
        test.ui.set_size(1920, 1080);
        test
    }

    fn show(files: &[(&str, &str)], widget: &str) -> Self {
        let mut test = Self::new(files);
        test.ui.show(widget);
        test.wait(FRAME);
        test
    }

    fn wait(&mut self, seconds: f32) {
        for _ in 0..(seconds / FRAME).round().max(1.0) as u32 {
            self.ui.update(&self.assets, FRAME);
        }
    }

    fn key(&mut self, key: &str) {
        self.ui.event(Event::Key(Name::new(key)));
        self.wait(FRAME);
    }

    fn point(&mut self, place: Vec2) {
        self.ui.event(Event::Pointer(place));
        self.wait(FRAME);
    }

    fn find(&self, name: &str) -> BoxInfo {
        self.ui.find(name).unwrap_or_else(|| panic!("{name} is not there: {:#?}", self.ui.boxes()))
    }

    fn focus(&self) -> String {
        self.ui.boxes().into_iter().find(|info| info.is_focused).map_or_else(String::new, |info| info.name)
    }
}

#[test]
fn buttons_do_what_their_file_says() {
    let mut test = Test::show(&[], "ui/menu.ron");
    assert!(test.ui.is_modal() && test.ui.pauses());
    assert!(test.ui.click("shop"));
    test.wait(FRAME);
    assert_eq!(test.ui.shown().collect::<Vec<_>>(), ["ui/menu.ron", "ui/shop.ron"]);

    assert!(test.ui.click("Buy"), "a box can be found by its text as well");
    assert!(test.ui.called("bought") && !test.ui.called("play"));
    test.ui.forget_calls();
    // The menu below is covered.
    test.ui.click("play");
    assert!(!test.ui.called("play"));
    test.key("Escape");
    assert!(!test.ui.is_shown("ui/shop.ron") && !test.ui.called("back"));

    test.ui.click("leave");
    assert_eq!(test.ui.get("left"), Some(&Datum::Bool(true)));
    assert_eq!(test.ui.take_requests(), [Request::Restart, Request::Quit]);
    test.ui.click("locked");
    assert_eq!(test.ui.take_requests(), []);
    test.ui.click("play");
    test.wait(FRAME);
    assert!(test.ui.called("play") && test.ui.boxes().is_empty() && !test.ui.pauses());
    assert!(!test.ui.event(Event::Key(Name::new("W"))), "the keys belong to the game again");
}

#[test]
fn letting_go_somewhere_else_is_no_click() {
    let mut test = Test::show(&[], "ui/menu.ron");
    let (play, shop) = (test.find("play").rect.center(), test.find("shop").rect.center());
    test.point(play);
    test.ui.event(Event::Down);
    test.point(shop);
    test.ui.event(Event::Up);
    assert!(!test.ui.called("play") && !test.ui.is_shown("ui/shop.ron"));
}

#[test]
fn everything_can_be_reached_with_the_keys() {
    let mut test = Test::show(&[], "ui/menu.ron");
    assert_eq!(test.focus(), "play");
    let mut way = Vec::new();
    for key in ["Right", "Down", "Down", "Down", "Down", "Down", "Up", "Tab", "Tab"] {
        test.key(key);
        way.push(test.focus());
    }
    // Below the last comes the first again, and what is locked is left out.
    assert_eq!(way, ["shop", "volume", "rays", "size", "leave", "play", "leave", "play", "shop"]);
    test.key("Enter");
    assert!(test.ui.is_shown("ui/shop.ron"));
    assert_eq!(test.focus(), "", "nothing there asked for the focus");
    test.key("Enter");
    assert_eq!(test.focus(), "buy", "the first key only shows where it is");
    test.key("Escape");
    test.key("Q");
    assert_eq!(test.ui.take_requests(), [Request::Restart, Request::Quit], "some buttons have a key");
}

#[test]
fn values_are_changed_with_the_mouse_and_with_keys() {
    let mut test = Test::show(&[], "ui/menu.ron");
    let rect = test.find("volume").rect;
    assert_eq!((rect.min, rect.size()), (vec2(40.0, 111.2), vec2(420.0, 40.0)));
    // 10 on both sides do not count, which leaves 400.
    test.point(rect.min + vec2(130.0, 20.0));
    test.ui.event(Event::Down);
    assert_eq!(test.ui.number("volume"), 0.3);
    test.point(rect.min + vec2(9999.0, 500.0));
    assert_eq!(test.ui.number("volume"), 1.0, "the slider is held even if the mouse leaves it");
    assert_eq!(test.find("filled").rect.size().x, 400.0);
    test.ui.event(Event::Up);
    for _ in 0..3 {
        test.key("Left");
    }
    assert_eq!(test.ui.number("volume"), 0.7, "and not 0.70000005");

    test.ui.click("rays");
    assert_eq!(test.ui.get("rays"), Some(&Datum::Bool(true)));
    test.ui.click("rays");
    assert_eq!(test.ui.get("rays"), Some(&Datum::Bool(false)));

    let mut seen = vec![test.find("size").text];
    test.ui.click("size");
    test.wait(FRAME);
    seen.push(test.find("size").text);
    test.key("Right");
    seen.push(test.find("size").text);
    assert_eq!(test.ui.get("size"), Some(&Datum::from("x")));
    test.key("Right");
    seen.push(test.find("size").text);
    test.key("Left");
    seen.push(test.find("size").text);
    assert_eq!(seen, ["small", "large", "own", "small", "own"]);
}

#[test]
fn names_can_be_typed() {
    let file = r##"(kind: Menu, back: [Hide], root: (layout: Column, padding: 10, children: [
        (name: "field", input: "name", hint: "Your name", width: 300, padding: 8, icon: "M4 4 H20 V20 Z", focus: true,
         press: [Call("named")]),
        (name: "ok", text: "OK", press: [Call("ok")]),
    ]))"##;
    let mut test = Test::show(&[("ui/name.ron", file)], "ui/name.ron");
    let shown = |test: &Test| {
        let boxes = test.ui.boxes();
        boxes
            .into_iter()
            .find(|info| !info.text.is_empty() && info.text != "OK")
            .map_or(String::new(), |info| info.text)
    };
    assert_eq!(shown(&test), "Your name");
    test.ui.click("field");
    assert!(test.ui.is_typing());
    let write = |test: &mut Test, text: &str| {
        test.ui.event(Event::Text(text.to_owned()));
        test.wait(FRAME);
    };
    write(&mut test, "Quy\u{301}t");
    // The last letters are still being put together, which only shows.
    test.ui.event(Event::Marked(" Vie".to_owned()));
    test.wait(FRAME);
    assert_eq!(shown(&test), "Quy\u{301}t Vie");
    assert_eq!(test.ui.get("name"), Some(&Datum::from("Quy\u{301}t")));
    write(&mut test, " Việt");
    assert_eq!(test.ui.get("name"), Some(&Datum::from("Quy\u{301}t Việt")));

    // Accents leave together with their letter.
    for key in ["Home", "Right", "Right", "Right", "BackSpace"] {
        test.key(key);
    }
    write(&mut test, "a");
    assert_eq!(test.ui.get("name"), Some(&Datum::from("Quat Việt")));
    test.key("End");
    test.key("Left");
    test.key("Delete");
    test.key("SpaceBar");
    assert_eq!(shown(&test), "Quat Việ", "a space comes as a text, not as a key");
    test.key("Enter");
    assert!(test.ui.called("named") && !test.ui.is_typing());

    // A click between two letters goes on from there.
    let rect = test.ui.boxes().into_iter().find(|info| info.text.starts_with("Quat")).unwrap().rect;
    test.point(rect.min + vec2(1.0, 8.0));
    test.ui.event(Event::Down);
    test.ui.event(Event::Up);
    write(&mut test, "!");
    assert_eq!(shown(&test), "!Quat Việ");
    test.key("Escape");
    assert!(test.ui.is_shown("ui/name.ron") && !test.ui.is_typing(), "the first escape only ends the typing");
    test.key("Escape");
    assert!(!test.ui.is_shown("ui/name.ron"));
}

#[test]
fn texts_change_with_the_language() {
    let files = [
        ("ui/hello.ron", r##"(root: (children: [(name: "a", text: "#hello"), (name: "b", text: "{place}")]))"##),
        ("texts/en.ron", r#"{"hello": "{count} {count|lamp|lamps}", "yard": "The yard"}"#),
        ("texts/vi.ron", r#"{"hello": "{count} ngọn đèn", "yard": "Khoảng sân"}"#),
    ];
    let mut test = Test::new(&files);
    test.ui.set("count", 1.0);
    test.ui.set("place", "#yard");
    test.ui.show("ui/hello.ron");
    test.wait(FRAME);
    assert_eq!((test.find("a").text, test.find("b").text), ("1 lamp".to_owned(), "The yard".to_owned()));
    test.ui.language = "vi".to_owned();
    test.wait(FRAME);
    assert_eq!((test.find("a").text, test.find("b").text), ("1 ngọn đèn".to_owned(), "Khoảng sân".to_owned()));
}

#[test]
fn boxes_come_and_go_softly() {
    let file = r##"(root: (children: [(
        name: "note", width: 100, height: 100, background: "#ffffff", visible: "near",
        enter: (time: 0.5, curve: Linear, offset: (0, 50)), leave: (time: 0.25, curve: Linear),
    )]))"##;
    let mut test = Test::show(&[("ui/note.ron", file)], "ui/note.ron");
    let opacity = |test: &mut Test| test.ui.paint().quads.first().map_or(0.0, |quad| quad.color[3]);
    assert_eq!(opacity(&mut test), 0.0);
    test.ui.set("near", true);
    test.wait(0.25);
    assert!((opacity(&mut test) - 0.5).abs() < 0.05, "{}", opacity(&mut test));
    let place = test.ui.paint().quads[0].center[1];
    assert!((place - 75.0).abs() < 3.0, "it is halfway from 100 to 50: {place}");
    test.wait(0.5);
    assert_eq!(opacity(&mut test), 1.0);
    test.ui.set("near", false);
    test.wait(0.125);
    assert!((opacity(&mut test) - 0.5).abs() < 0.08);
    // The whole widget leaves the same way.
    test.ui.set("near", true);
    test.wait(0.6);
    test.ui.hide("ui/note.ron");
    test.wait(0.125);
    assert!(!test.ui.is_shown("ui/note.ron") && test.ui.find("note").is_some());
    test.wait(0.2);
    assert!(test.ui.find("note").is_none());
    assert_eq!(test.ui.paint().quads, []);
}

#[test]
fn boxes_are_repeated_with_values_of_their_own() {
    let mut test = Test::new(&[]);
    test.ui.set("lamps", 6.0);
    test.ui.set("lit", 2.0);
    test.ui.show("ui/bar.ron");
    test.wait(FRAME);
    let lamps = |test: &Test| test.ui.boxes().iter().filter(|info| info.name == "lamp").count();
    assert_eq!(lamps(&test), 2);
    assert_eq!(test.find("2 of 6").rect.min.x, 2.0 * 38.0);
    test.ui.set("lit", 5.0);
    test.wait(FRAME);
    assert_eq!(lamps(&test), 5);
    assert!(!test.ui.is_modal() && !test.ui.event(Event::Down), "a bar does not take the mouse");
}

#[test]
fn labels_follow_places_in_the_world() {
    let label =
        r##"(root: (width: "fit", height: "fit", at: (0.5, 1), padding: 10, background: "#000", text: "{name}"))"##;
    let mut test = Test::new(&[("ui/label.ron", label)]);
    test.ui.set("name", "nobody");
    for x in [300.0, 400.0] {
        for (key, name) in [(1, "Mai"), (2, "Rivet")] {
            let own = Data::from([("name".to_owned(), Datum::from(name))]);
            test.ui.pin(key, "ui/label.ron", own, vec2(x, 200.0 * key as f32), 0.5);
        }
        test.wait(FRAME);
    }
    let [mai, rivet] = ["Mai", "Rivet"].map(|name| test.find(name).rect);
    assert_eq!((mai.center().x, mai.max.y, rivet.max.y), (400.0, 200.0, 400.0), "the lower edge is at the place");
    assert!((mai.size().y - (24.0 * 1.3 + 20.0) * 0.5).abs() < 0.1, "at half the size");
    // Whatever nobody asks for any more is gone.
    test.wait(2.0 * FRAME);
    assert!(test.ui.boxes().is_empty());
}

#[test]
fn everything_is_drawn_at_its_place_on_every_screen() {
    let file = r##"(root: (layout: Stack, padding: 100, children: [(
        width: 200, height: 100, at: (1, 1), background: "#ff0000", shadow: (blur: 20), border: (2, "#fff"), clip: true,
        children: [(text: "One <b>two</>", size: 20), (icon: "M0 0 H24 V24 H0 Z", size: 40)],
    )]), styles: {"b": (color: "#00ff00")})"##;
    let mut test = Test::show(&[("ui/box.ron", file)], "ui/box.ron");
    for (width, height, scale) in [(1920, 1080, 1.0), (3840, 2160, 2.0), (1080, 1920, 1.0)] {
        test.ui.set_size(width, height);
        test.wait(FRAME);
        let list = test.ui.paint();
        let corner = vec2(width as f32, height as f32) - 100.0 * scale;
        let quads: Vec<_> = list.quads.iter().map(|quad| (quad.kind, Vec2::from(quad.center))).collect();
        // A shadow, its box, six letters without the space, and the icon.
        assert_eq!(quads.len(), 2 + 6 + 1);
        assert_eq!(quads[0].0, draw::SHADOW);
        assert_eq!(quads[1], (draw::BOX, corner - vec2(100.0, 50.0) * scale));
        let from = corner - vec2(200.0, 100.0) * scale;
        assert_eq!(quads[8], (draw::PICTURE, from + vec2(20.0, 26.0 + 20.0) * scale));
        let line: Vec<f32> = quads[2..8].iter().map(|(_, center)| center.x).collect();
        assert!(line.is_sorted() && line[0] > from.x && line[5] < from.x + 100.0 * scale);
        let green = |i: usize| list.quads[i].color == [0.0, 1.0, 0.0, 1.0];
        assert!(!green(4) && green(5) && green(7));
        assert_eq!(list.quads[8].clip, [from.x, from.y, corner.x, corner.y]);
    }
}

#[test]
fn looks_change_while_the_mouse_is_there() {
    let mut test = Test::show(&[], "ui/menu.ron");
    let play = test.find("play").rect.center();
    let color = |test: &mut Test| {
        let quads = test.ui.paint().quads;
        quads.iter().find(|quad| (Vec2::from(quad.center) - play).length() < 1.0).unwrap().color[0]
    };
    // It has the focus, which looks the same as the mouse over it.
    test.wait(0.5);
    assert!(color(&mut test) > 0.99);
    test.point(vec2(1500.0, 900.0));
    test.wait(0.5);
    let dark = color(&mut test);
    assert!((dark - 32.0 / 255.0).abs() < 0.01, "{dark}");
    test.point(play);
    let soon = color(&mut test);
    test.wait(0.5);
    assert!(dark < soon && soon < 0.99 && color(&mut test) > 0.99, "{soon}");
}

#[test]
fn mistakes_in_a_file_leave_the_rest_alone() {
    let files = [("ui/bad.ron", r#"(root: (text: "{nothing} here"))"#), ("ui/worse.ron", "(root: (tekst: 1))")];
    let mut test = Test::show(&files, "ui/bad.ron");
    test.ui.show("ui/worse.ron");
    test.ui.show("ui/missing.ron");
    test.ui.show("ui/menu.ron");
    test.wait(2.0 * FRAME);
    assert_eq!(test.ui.boxes()[0].text, "{nothing} here", "the text shows what is missing");
    assert!(test.ui.click("play") && test.ui.called("play"));
}
