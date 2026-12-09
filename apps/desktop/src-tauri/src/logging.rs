//! Secret-free logging helpers. Only codes and fixed operation labels reach
//! warn/error level; raw error text is allowed only at debug level and only
//! when the caller passes a typed error known to contain no URL or credential.

use crate::commands::CommandError;

/// Stable, snake_case code for a command error. Never derived from `Display`:
/// reqwest messages can echo a subscription URL with its token.
pub(crate) fn error_code(error: &CommandError) -> &'static str {
    error.code()
}

/// Warn with an operation label and a code, never an error message.
#[allow(dead_code)]
pub(crate) fn warn_code(operation: &str, code: &str) {
    log::warn!(target: "mglaroute", "op={operation} code={code} operation failed");
}

/// Debug with an operation label and a stable code, never an error message.
/// Used for expected skips (for example a probe tick that collides with an
/// in-flight run of the same domain) that must not surface at warn level.
pub(crate) fn debug_code(operation: &str, code: &str) {
    log::debug!(target: "mglaroute", "op={operation} code={code} skipped (debug)");
}

/// Debug-only raw error text. Callers MUST pass a secret-free typed error;
/// reqwest and updater errors must be classified by code instead.
pub(crate) fn debug_error(operation: &str, error: &impl std::fmt::Display) {
    log::debug!(target: "mglaroute", "op={operation} error={error} operation failed (debug)");
}

/// Stable code for an `io::ErrorKind`; never includes a path.
pub(crate) fn io_code(error: &std::io::Error) -> &'static str {
    match error.kind() {
        std::io::ErrorKind::NotFound => "io_not_found",
        std::io::ErrorKind::PermissionDenied => "io_permission_denied",
        std::io::ErrorKind::AlreadyExists => "io_already_exists",
        std::io::ErrorKind::InvalidInput => "io_invalid_input",
        std::io::ErrorKind::TimedOut => "io_timed_out",
        std::io::ErrorKind::Interrupted => "io_interrupted",
        std::io::ErrorKind::WouldBlock => "io_would_block",
        std::io::ErrorKind::UnexpectedEof => "io_unexpected_eof",
        std::io::ErrorKind::ConnectionRefused => "io_connection_refused",
        std::io::ErrorKind::ConnectionReset => "io_connection_reset",
        std::io::ErrorKind::BrokenPipe => "io_broken_pipe",
        _ => "io_other",
    }
}

#[cfg(test)]
mod tests {
    use crate::commands::CommandError;

    use super::{error_code, io_code};

    #[test]
    fn io_codes_are_stable_and_path_free() {
        let not_found = std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "C:\\secret\\subscription-url?token=abc",
        );
        let denied = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "secret path");
        let other = std::io::Error::other("secret path");
        assert_eq!(io_code(&not_found), "io_not_found");
        assert_eq!(io_code(&denied), "io_permission_denied");
        assert_eq!(io_code(&other), "io_other");
    }

    #[test]
    fn debug_error_has_secret_free_production_call_sites() {
        let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src"));
        let files = [
            "commands/mod.rs",
            "commands/probe.rs",
            "commands/subscription.rs",
            "commands/update.rs",
        ];
        let mut sites = 0;
        for file in files {
            let text = std::fs::read_to_string(root.join(file))
                .unwrap_or_else(|error| panic!("{file} must be readable: {error}"));
            if text.contains("logging::debug_error(") {
                sites += 1;
            }
        }
        assert!(
            sites >= 4,
            "debug detail must be reachable from typed command-error sites, found {sites}"
        );
    }

    #[test]
    fn all_command_error_codes_are_stable_and_secret_free() {
        let cases = [
            (CommandError::ConnectionBusy, "connection_busy"),
            (CommandError::ProbeBusy, "probe_busy"),
            (CommandError::MutationBusy, "mutation_busy"),
            (CommandError::NotFound, "not_found"),
            (CommandError::InvalidInput, "invalid_input"),
            (CommandError::Storage, "storage"),
            (CommandError::Fetch, "fetch"),
            (CommandError::Core, "core"),
            (CommandError::PortInUse, "port_in_use"),
            (CommandError::Proxy, "proxy"),
            (CommandError::Probe, "probe"),
            (CommandError::Unsupported, "unsupported"),
            (CommandError::UpdateBusy, "update_busy"),
            (CommandError::Update, "update"),
        ];
        for (error, expected) in cases {
            let code = error_code(&error);
            assert_eq!(code, expected);
            assert!(!code.contains("://"), "{code}");
            assert!(!code.contains("failed to"), "{code}");
        }
    }
}
