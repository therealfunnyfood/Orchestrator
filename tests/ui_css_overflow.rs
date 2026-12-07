//! Static checks that the overflow/cut-off CSS fixes stay in place (dialogs, popovers, tables, long paths).

const CSS: &str = include_str!("../ui/app.css");

fn rule(sel: &str) -> String {
    let css = CSS.replace("\r\n", "\n");
    let head = format!("{sel} {{");
    let start = css
        .lines()
        .find(|l| l.starts_with(&head))
        .unwrap_or_else(|| panic!("no rule for {sel}"));
    start[..start.find('}').expect("closing brace") + 1].to_string()
}

#[test]
fn new_thread_dialog_scrolls_on_a_short_window() {
    assert!(rule(".dlg-bg").contains("overflow-y: auto"));
}

#[test]
fn mix_popover_is_height_limited_and_scrolls() {
    let r = rule(".mixpop");
    assert!(r.contains("max-height") && r.contains("overflow-y: auto"));
}

#[test]
fn palette_list_fits_a_short_window() {
    assert!(rule("#qi-list").contains("calc(100vh"));
}

#[test]
fn setup_top_is_reachable_when_taller_than_window() {
    assert!(!rule(".setup-bg").contains("place-items: center;"));
    assert!(rule(".setup").contains("margin-block: auto"));
}

#[test]
fn wide_tables_and_long_words_stay_inside_the_page() {
    assert!(rule(".md").contains("overflow-wrap"));
    let t = rule(".md table");
    assert!(t.contains("overflow-x: auto") && t.contains("max-width: 100%"));
}

#[test]
fn long_paths_wrap_in_cards_player_and_subtitles() {
    let css = CSS.replace("\r\n", "\n");
    assert!(css.contains(".qcard, .ndcard, .nd-player, .page .sub { overflow-wrap: anywhere; }"));
}

#[test]
fn queued_messages_box_is_height_limited() {
    assert!(rule(".queue").contains("max-height"));
}
