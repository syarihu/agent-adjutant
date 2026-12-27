//! The persona routes.

use super::super::routes::Route;
use super::fixtures::*;

#[test]
fn the_persona_routes_are_every_boards_and_the_icon_takes_a_key_and_never_a_path() {
    assert_eq!(parsed("GET", "/api/personas"), Ok(Some(Route::Personas)));
    assert_eq!(
        parsed("POST", "/api/personas"),
        Ok(Some(Route::SetPersonas))
    );
    assert_eq!(
        parsed("GET", "/api/personas/icon/file:01.png"),
        Ok(Some(Route::PersonaIcon("file:01.png".to_string())))
    );
    let tasks_route = |query: &[(&str, &str)]| {
        let mut req = request("GET", "/api/personas/tasks", &[]);
        req.query = query
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Route::parse(&req)
    };
    assert_eq!(
        tasks_route(&[("key", "file:01.png")]),
        Ok(Some(Route::PersonaTasks("file:01.png".to_string())))
    );
    assert_eq!(
        tasks_route(&[("key", "kuri")]),
        Ok(Some(Route::PersonaTasks("kuri".to_string())))
    );
    assert!(tasks_route(&[]).is_err());
    assert!(tasks_route(&[("key", "   ")]).is_err());
    let too_long = "a".repeat(129);
    assert!(tasks_route(&[("key", &too_long)]).is_err());
    assert_eq!(parsed("POST", "/api/personas/tasks"), Ok(None));
    // Only a GET reads an image; nothing is written through this path.
    assert_eq!(parsed("POST", "/api/personas/icon/file:01.png"), Ok(None));
    assert_eq!(parsed("DELETE", "/api/personas"), Ok(None));
    for route in [
        Route::<String>::Personas,
        Route::SetPersonas,
        Route::PersonaIcon("k".to_string()),
        Route::PersonaTasks("k".to_string()),
    ] {
        assert!(!route.resident_only());
    }
}
