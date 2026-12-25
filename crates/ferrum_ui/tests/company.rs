//! What the game says to one of several players.

use ferrum_asset::{Assets, widget::Datum};
use ferrum_ui::{News, Part, Ui};

const SHOP: &str = r#"(kind: Menu, root: (children: [
    (name: "coins", text: "{coins} coins, {open} open"),
    (name: "buy", at: (0, 0.3), width: 200, height: 50, text: "Buy", press: [Call("buy"), Hide]),
    (name: "loud", at: (0, 0.6), width: 200, height: 50, text: "Loud", toggle: "is_loud"),
]))"#;

fn assets() -> Assets {
    Assets::from_texts(&[("shop.ron", SHOP)])
}

fn said(player: Option<u32>, is_shown: bool) -> News {
    News { player, widget: "shop.ron".to_owned(), is_shown }
}

#[test]
fn each_player_has_values_and_widgets_of_their_own() {
    let assets = assets();
    let mut ui = Ui::default();
    ui.take_part(Part::Host, 0);
    ui.set("open", 3.0);
    for (player, coins) in [(0, 10.0), (1, 20.0)] {
        let before = ui.speak_to(Some(player));
        ui.set("coins", coins);
        ui.show("shop.ron");
        assert_eq!((before, ui.number("coins"), ui.number("open")), (None, coins, 3.0));
        assert!(ui.is_shown("shop.ron"));
        ui.speak_to(before);
    }
    ui.update(&assets, 0.1);
    assert_eq!(ui.find("coins").unwrap().text, "10 coins, 3 open", "that is what the player here sees");
    assert_eq!(ui.values_for(1).get("coins"), Some(&Datum::Number(20.0)));
    assert_eq!(ui.values_for(1).get("open"), Some(&Datum::Number(3.0)));
    assert_eq!(ui.take_news(), [said(Some(1), true)], "nobody else has to know what the player here sees");

    ui.show("shop.ron");
    ui.hide("shop.ron");
    assert_eq!(ui.take_news(), [said(None, true), said(None, false)]);
    ui.set("settings.volume", 0.5);
    assert!(!ui.values_for(1).contains_key("settings.volume"));
}

#[test]
fn a_button_is_heard_by_the_code_of_whoever_pressed_it() {
    let assets = assets();
    let mut ui = Ui::default();
    ui.take_part(Part::Host, 0);
    ui.call_from(2, "buy");
    let mut heard = |player| {
        ui.speak_to(player);
        ui.called("buy")
    };
    assert_eq!([heard(None), heard(Some(0)), heard(Some(1)), heard(Some(2))], [true, false, false, true]);
    ui.forget_calls();
    ui.speak_to(None);
    assert!(!ui.called("buy"));

    // On the computer of the guest, the same goes to the host.
    let mut ui = Ui::default();
    ui.take_part(Part::Guest, 2);
    ui.set("coins", 1.0);
    ui.set("open", 1.0);
    ui.show("shop.ron");
    ui.update(&assets, 0.1);
    ui.click("loud");
    ui.click("buy");
    let (calls, typed, closed) = ui.take_deeds();
    assert_eq!(calls, ["buy"]);
    assert_eq!(typed, [("is_loud".to_owned(), Datum::Bool(true))]);
    assert_eq!(closed, ["shop.ron"]);
    assert!(ui.take_news().is_empty());
}
