use tauri::ipc::Origin;

#[test]
fn native_event_subscriptions_are_scoped_to_the_local_main_window() -> Result<(), String> {
    let mut context = super::desktop_context();
    let authority = context.runtime_authority_mut();
    let remote = Origin::Remote {
        url: "https://example.invalid"
            .parse()
            .map_err(|error| format!("invalid test origin: {error}"))?,
    };
    for command in ["plugin:event|listen", "plugin:event|unlisten"] {
        assert!(
            authority
                .resolve_access(command, "main", "main", &Origin::Local)
                .is_some(),
            "missing required subscription: {command}"
        );
        assert!(
            authority
                .resolve_access(command, "other", "other", &Origin::Local)
                .is_none(),
            "subscription escaped its window: {command}"
        );
        assert!(
            authority
                .resolve_access(command, "main", "main", &remote)
                .is_none(),
            "remote content received a subscription grant: {command}"
        );
    }
    Ok(())
}

#[test]
fn production_frontend_cannot_call_unused_plugin_commands() {
    let mut context = super::desktop_context();
    let authority = context.runtime_authority_mut();
    // App commands remain governed by their Rust boundaries; this checks plugin ACL resolution.
    let unexpected = [
        "plugin:event|emit",
        "plugin:event|emit_to",
        "plugin:dialog|open",
        "plugin:window|close",
        "plugin:window|set_focus",
        "plugin:window|is_visible",
        "plugin:webview|create_webview_window",
        "plugin:app|version",
        "plugin:resources|close",
        "plugin:wdio|execute",
    ]
    .into_iter()
    .filter(|command| {
        authority
            .resolve_access(command, "main", "main", &Origin::Local)
            .is_some()
    })
    .collect::<Vec<_>>();
    assert!(unexpected.is_empty(), "unused IPC grants: {unexpected:?}");
}
