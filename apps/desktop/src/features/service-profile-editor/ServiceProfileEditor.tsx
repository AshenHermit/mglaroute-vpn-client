import type { ServiceProfile } from "@mglaroute/contracts";
import { useEffect, useState } from "react";
import { Button } from "../../components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "../../components/ui/card";
import { Switch } from "../../components/ui/switch";
import { invoke } from "../../lib/invoke";
import { useAppStore } from "../../stores/app.store";
import { ServiceProfileDialog } from "./ServiceProfileDialog";

type DialogState = {
  mode: "add" | "edit";
  profileId: string | null;
};

export function ServiceProfileEditor() {
  const serviceProfiles = useAppStore((store) => store.serviceProfiles);
  const setServiceProfiles = useAppStore((store) => store.setServiceProfiles);
  const setNotice = useAppStore((store) => store.setNotice);
  const [dialog, setDialog] = useState<DialogState | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);

  const load = async () => {
    try {
      const rows = await invoke("service_profile_list");
      setServiceProfiles(rows);
    } catch {
      setNotice("Could not load service profiles", "error");
    }
  };

  useEffect(() => {
    let active = true;
    void invoke("service_profile_list")
      .then((rows) => {
        if (active) setServiceProfiles(rows);
      })
      .catch(() => {
        if (active) setNotice("Could not load service profiles", "error");
      });
    return () => {
      active = false;
    };
  }, [setServiceProfiles, setNotice]);

  const toggle = async (id: string, isEnabled: boolean) => {
    setBusyId(id);
    try {
      const updated = await invoke("service_profile_update", { id, isEnabled });
      setServiceProfiles(serviceProfiles.map((row) => (row.id === id ? updated : row)));
      await load();
    } catch {
      setNotice("Could not update service profile", "error");
    } finally {
      setBusyId(null);
    }
  };

  const remove = async (id: string) => {
    setBusyId(id);
    try {
      await invoke("service_profile_remove", { id });
      await load();
    } catch {
      setNotice("Could not remove service profile", "error");
    } finally {
      setBusyId(null);
    }
  };

  const onSaved = (saved: ServiceProfile) => {
    const mode = dialog?.mode ?? "add";
    if (mode === "edit") {
      setServiceProfiles(
        serviceProfiles.map((row) => (row.id === saved.id ? saved : row)),
      );
    } else {
      setServiceProfiles([...serviceProfiles, saved]);
    }
    void load();
  };

  const activeProfile =
    dialog?.mode === "edit"
      ? serviceProfiles.find((row) => row.id === dialog.profileId) ?? null
      : null;

  return (
    <Card>
      <CardHeader className="flex-row items-center justify-between gap-4">
        <CardTitle>Service profiles</CardTitle>
        <Button
          data-testid="open-add-profile"
          onClick={() => setDialog({ mode: "add", profileId: null })}
        >
          Add profile
        </Button>
      </CardHeader>
      <CardContent className="overflow-y-auto">
        {serviceProfiles.length === 0 ? (
          <p className="text-sm text-muted-foreground">No service profiles yet.</p>
        ) : (
          <div className="grid gap-3 @container">
            {serviceProfiles.map((profile) => (
              <div
                key={profile.id}
                className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border p-3"
              >
                <div className="min-w-0">
                  <p className="truncate font-medium">{profile.name}</p>
                  <p className="text-xs text-muted-foreground">
                    {profile.testUrls.length} test {profile.testUrls.length === 1 ? "URL" : "URLs"}
                  </p>
                </div>
                <div className="flex items-center gap-3">
                  <label className="flex items-center gap-2 text-sm">
                    <Switch
                      checked={profile.isEnabled}
                      aria-label={`Enable ${profile.name}`}
                      disabled={busyId === profile.id}
                      onCheckedChange={(checked) => void toggle(profile.id, checked)}
                    />
                    Enable
                  </label>
                  <Button
                    variant="secondary"
                    data-testid={`edit-profile-${profile.id}`}
                    onClick={() => setDialog({ mode: "edit", profileId: profile.id })}
                  >
                    Edit
                  </Button>
                  <Button
                    variant="danger"
                    disabled={busyId === profile.id}
                    onClick={() => void remove(profile.id)}
                  >
                    Delete
                  </Button>
                </div>
              </div>
            ))}
          </div>
        )}
      </CardContent>

      <ServiceProfileDialog
        key={dialog ? `${dialog.mode}:${dialog.profileId ?? "new"}` : "closed"}
        open={dialog !== null}
        mode={dialog?.mode ?? "add"}
        profile={activeProfile}
        onClose={() => setDialog(null)}
        onSaved={onSaved}
      />
    </Card>
  );
}
