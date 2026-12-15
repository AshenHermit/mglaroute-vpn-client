//! Source assertions for the update command surface. Native updater/shell
//! calls cannot run in a headless unit test, so these pin the production
//! ordering: acquire every domain, claim the shutdown gate, download/install,
//! and leave the live connection untouched. Validate URLs before shell open.

const UPDATE_SOURCE_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/commands/update.rs");

fn update_source() -> String {
    std::fs::read_to_string(UPDATE_SOURCE_PATH).unwrap_or_default()
}

fn install_body(source: &str) -> &str {
    let start = source
        .find("pub(crate) async fn update_install")
        .expect("install command must exist");
    let rest = &source[start..];
    let end = rest
        .find("\n#[tauri::command]")
        .unwrap_or(rest.len());
    &rest[..end]
}

#[test]
fn install_source_never_tears_down_or_reconnects_the_vpn() {
    let source = update_source();
    let body = install_body(&source);
    for forbidden in [
        "cleanup(",
        "set_desired_connected(false)",
        "connect_impl(",
        "update_reconnect",
        "active_profile_id",
        "ConnectionStatus",
    ] {
        assert!(
            !body.contains(forbidden),
            "install must not touch the live connection: found `{forbidden}`"
        );
    }
}

#[test]
fn install_source_installs_before_restart_and_reports_generic_error() {
    let source = update_source();
    let body = install_body(&source);
    let install = body
        .find("update::install")
        .expect("install must call the update backend");
    let restart = body
        .find("app.restart()")
        .expect("successful install must restart the process");
    let error = body
        .find("Err(CommandError::Update)")
        .expect("failed install must map to the update error");
    assert!(install < restart, "download/install must precede restart");
    assert!(install < error, "failure path follows the install attempt");
    assert!(
        !body.contains("— VPN was disconnected"),
        "no UI notice may claim the VPN was torn down"
    );
}

#[test]
fn install_source_uses_shutdown_gate() {
    let source = update_source();
    let body = install_body(&source);
    let gate = body
        .find("begin_shutdown()")
        .expect("install must claim the idempotent shutdown gate");
    let abort = body
        .find("abort_shutdown()")
        .expect("failed install must release the gate");
    assert!(
        gate < abort,
        "a failed install must release the gate it claimed"
    );
    assert!(
        body[gate..].contains("UpdateBusy"),
        "second terminal action must be rejected as update_busy"
    );
}

#[test]
fn mobile_check_source_announces_only_and_never_offers_install() {
    let source = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/update/mobile.rs"
    ))
    .expect("mobile update source must be readable");
    assert!(
        source.contains("releases/latest/download/latest.json"),
        "mobile must read the public updater manifest"
    );
    assert!(
        source.contains("can_install_in_app: false"),
        "mobile must never offer in-app install"
    );
    assert!(
        source.contains("is_newer("),
        "mobile must compare versions before announcing"
    );
    assert!(
        source.contains("Err(())"),
        "mobile install must remain a no-op error"
    );
}

#[test]
fn open_source_validates_release_url_prefix() {
    let source = update_source();
    let validate = source
        .find("validate_release_url")
        .expect("open must validate the URL before launching it");
    let open = source
        .find("shell::open")
        .expect("open must use the shell opener");
    assert!(
        validate < open,
        "user-supplied URL must be checked before shell::open"
    );
}

/// Position of a guard's real `try_acquire()` call, not of its declaration or
/// any other textual mention. The name must be immediately followed (modulo
/// whitespace) by the acquire call.
fn try_acquire_position(source: &str, guard: &str) -> usize {
    source
        .match_indices(guard)
        .find_map(|(pos, _)| {
            let tail = &source[pos + guard.len()..];
            let rest = tail.trim_start();
            if rest.starts_with(".try_acquire()") {
                Some(pos)
            } else {
                None
            }
        })
        .unwrap_or_else(|| panic!("{guard} must be acquired with try_acquire()"))
}

#[test]
fn install_source_acquires_every_domain_guard_before_the_gate() {
    let source = update_source();
    let body = install_body(&source);
    let gate = body
        .find("begin_shutdown()")
        .expect("install must claim the shutdown gate after acquiring guards");
    for guard in ["connection_guard", "probe_guard", "current_probe_guard", "mutation_guard"] {
        let acquired = try_acquire_position(body, guard);
        assert!(
            acquired < gate,
            "{guard}.try_acquire() must run before the shutdown gate"
        );
    }
}

#[test]
fn install_source_waits_for_all_domain_permits_with_one_shot_removed() {
    let source = update_source();
    let body = install_body(&source);

    // Every guard acquisition must be a closure passed to the bounded wait —
    // no bare one-shot try_acquire() that fails while a scheduler tick holds
    // the slot. The helper itself owns the short sleep loop and 2 s deadline.
    let mut acquisitions = 0;
    for (pos, _) in body.match_indices(".try_acquire()") {
        let prefix = &body[pos.saturating_sub(120)..pos];
        assert!(
            prefix.contains("wait_for_permit(deadline, || "),
            "one-shot try_acquire() must not block Install while a scheduler holds a guard"
        );
        acquisitions += 1;
    }
    assert!(
        acquisitions >= 4,
        "all four domain guards must use bounded wait"
    );
    assert!(
        body.contains("Duration::from_secs(2)"),
        "bounded wait must have a two-second deadline"
    );
}
