//! The terminal assets.

use super::super::assets::vendor_asset;
use super::super::routes::Route;
use super::fixtures::*;

#[test]
fn the_terminal_assets_are_only_served_by_the_resident_server() {
    assert!(matches!(
        parsed("GET", "/vendor/xterm.js"),
        Ok(Some(r @ Route::Asset(..))) if r.resident_only()
    ));
    assert!(matches!(
        parsed("GET", "/vendor/xterm.css"),
        Ok(Some(r @ Route::Asset(..))) if r.resident_only()
    ));
    let (kind, js) = vendor_asset("/vendor/xterm.js").unwrap();
    assert!(kind.starts_with("text/javascript"));
    assert!(js.starts_with("/*! xterm.js - MIT License"));
    assert!(js.contains("Permission is hereby granted"));
    // The library and addons come in the one script, each defining its global.
    for global in ["Terminal", "FitAddon", "Unicode11Addon", "WebLinksAddon"] {
        assert!(js.contains(global), "{global}");
    }
    assert!(!js.contains("sourceMappingURL"));
    let (kind, css) = vendor_asset("/vendor/xterm.css").unwrap();
    assert!(kind.starts_with("text/css"));
    assert!(css.starts_with("/*! xterm.js - MIT License"));
    assert!(css.contains(".xterm"));
    assert!(vendor_asset("/vendor/other.js").is_none());
    assert_eq!(parsed("GET", "/vendor/other.js"), Ok(None));
}
