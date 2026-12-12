//! Update command surface. Install is a terminal action: it waits briefly for
//! every domain guard so scheduler ticks do not spuriously block it, claims the
//! shutdown gate, then downloads/installs and restarts. The live connection is
//! never torn down here: the running core, proxy and VPN stay up until the
//! installer replaces the process, so a failed download leaves the user online.
//! Native updater errors and user-supplied URLs never reach logs.

use std::time::{Duration, Instant};

use tauri::AppHandle;

use super::{AppState, CommandError};
use crate::state::{emit, MutationError};
use crate::update::{self, EVENT_UPDATE_PROGRESS};

/// Bounded wait for one domain permit. Scheduler ticks hold these slots for a
/// short time; a one-shot probe would fail Install while a 60 s cycle is busy.
/// Only a permit still unavailable at the deadline maps to `update_busy`.
async fn wait_for_permit<T, F>(deadline: Instant, mut acquire: F) -> Result<T, MutationError>
where
    F: FnMut() -> Result<T, MutationError>,
{
    loop {
        match acquire() {
            Ok(permit) => return Ok(permit),
            Err(MutationError::Busy) => {
                if Instant::now() >= deadline {
                    return Err(MutationError::Busy);
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }
    }
}

#[tauri::command]
pub(crate) async fn update_check(app: AppHandle) -> Option<update::UpdateInfo> {
    update::check(&app).await
}

#[tauri::command]
pub(crate) async fn update_install(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<(), CommandError> {
    // Hold a permit from each domain until process replacement so no connect,
    // probe or mutation can race the download. The shared deadline caps the
    // total wait; the connection stays live throughout.
    let deadline = Instant::now() + Duration::from_secs(2);
    let (connection_guard, probe_guard, current_probe_guard, mutation_guard) = state.guards();
    let _connection = wait_for_permit(deadline, || connection_guard.try_acquire())
        .await
        .map_err(|_| CommandError::UpdateBusy)?;
    let _probe = wait_for_permit(deadline, || probe_guard.try_acquire())
        .await
        .map_err(|_| CommandError::UpdateBusy)?;
    let _current_probe = wait_for_permit(deadline, || current_probe_guard.try_acquire())
        .await
        .map_err(|_| CommandError::UpdateBusy)?;
    let _mutation = wait_for_permit(deadline, || mutation_guard.try_acquire())
        .await
        .map_err(|_| CommandError::UpdateBusy)?;

    if !crate::lifecycle::begin_shutdown() {
        return Err(CommandError::UpdateBusy);
    }

    // No teardown before download: the VPN, proxy and core stay up. A failure
    // only releases the gate so tray Exit and a retry still work.
    if update::install(&app, |progress| emit(EVENT_UPDATE_PROGRESS, progress))
        .await
        .is_err()
    {
        crate::lifecycle::abort_shutdown();
        crate::logging::debug_error("update_install", &CommandError::Update);
        crate::logging::warn_code("update_install", "update");
        return Err(CommandError::Update);
    }

    app.restart()
}

#[tauri::command]
#[allow(deprecated)]
pub(crate) fn update_open_releases(url: String) -> Result<(), CommandError> {
    if !update::validate_release_url(&url) {
        return Err(CommandError::InvalidInput);
    }

    #[cfg(desktop)]
    {
        tauri_plugin_shell::open::open(None, &url, None).map_err(|_| CommandError::Update)?;
    }
    #[cfg(not(desktop))]
    {
        return Err(CommandError::Unsupported);
    }

    Ok(())
}
