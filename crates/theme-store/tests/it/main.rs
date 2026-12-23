//! The screen tests of craft-theme-store, folded into the lib's test target.

use craft_theme::builtins;
use craft_theme_store::ui::AppearancePage;
use craft_theme_store::{SelectionChange, SuiteClient};
use craft_ui::contract::Bind;
use craft_ui::testing::{Fixture, trial};

/// The page over a memory suite with the first built-in theme a favourite; `keep_only` leaves out favourites, Size and
/// Contrast, as an app with its own appearance setting does.
fn page(keep_only: bool) -> Fixture {
    let favorites = vec![builtins()[0].id.clone()];
    let mut draft = SelectionChange::default();
    let mut fixture = Fixture::new(move |ui| {
        let client = SuiteClient::memory().view();
        let page = AppearancePage::new(&client, Bind::bound(&mut draft)).favorites(&favorites);
        let page = if keep_only { page.can_favorite(false).size(false).contrast(false) } else { page };
        page.show(ui);
    });
    fixture.settle();
    fixture
}

// An app that keeps its own appearance shows only what it keeps: no Size or Contrast row and no favourite star, while
// the mode, theme and Motion rows stay; the full page has them all.
#[trial]
fn an_app_with_its_own_appearance_shows_only_the_rows_it_keeps() {
    let star = format!("Remove from Favorites: {}", builtins()[0].name);
    let full = page(false);
    for label in ["Size", "Contrast", star.as_str()] {
        assert!(full.by_label(label).is_some(), "the full page has {label}");
    }
    let kept = page(true);
    for label in ["Size", "Contrast", star.as_str()] {
        assert!(kept.by_label(label).is_none(), "the kept page leaves out {label}");
    }
    for label in ["Appearance Mode", "Light Theme", "Dark Theme", "Motion"] {
        assert!(kept.by_label(label).is_some(), "the kept page keeps {label}");
    }
}

// The star of a theme chip has a key of its own under the chip's, so an app's explanation of the chip ("use this theme")
// does not stand in for the star's.
#[trial]
fn the_star_of_a_theme_chip_is_keyed_under_its_chip() {
    let favorites = vec![builtins()[0].id.clone()];
    let mut draft = SelectionChange::default();
    let mut fixture = Fixture::new(move |ui| {
        let client = SuiteClient::memory().view();
        AppearancePage::new(&client, Bind::bound(&mut draft)).favorites(&favorites).keys("settings").show(ui);
    });
    fixture.settle();
    let star = fixture.by_label(&format!("Remove from Favorites: {}", builtins()[0].name)).map(|star| star.node);
    let tree = fixture.tree();
    let key = star.and_then(|star| tree.key_of(star));
    let chip = key.and_then(|key| key.strip_suffix(".favorite"));
    let keyed = chip.is_some_and(|chip| chip.starts_with("settings.theme.") && !tree.find_key(chip).is_empty());
    assert!(keyed, "the star has its chip's key and a part: {key:?}");
}
