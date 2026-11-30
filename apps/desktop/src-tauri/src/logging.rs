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

/// Debug-only raw error text. Callers MUST pass a secret-free typed error;
/// reqwest and updater errors must be classified by code instead.
#[allow(dead_code)]
pub(crate) fn debug_error(operation: &str, error: &impl std::fmt::Display) {
    log::debug!(target: "mglaroute", "op={operation} error={error} operation failed (debug)");
}

#[cfg(test)]
mod tests {
    use crate::commands::CommandError;

    use super::error_code;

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
