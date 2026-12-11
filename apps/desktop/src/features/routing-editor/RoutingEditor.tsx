import type { RoutingProfile } from "@mglaroute/contracts";
import { useEffect, useState } from "react";
import { Button } from "../../components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "../../components/ui/card";
import { Switch } from "../../components/ui/switch";
import { invoke } from "../../lib/invoke";
import { useAppStore } from "../../stores/app.store";
import { RoutingProfileDialog } from "./RoutingProfileDialog";

type DialogState = {
  mode: "add" | "edit";
  profileId: string | null;
};

/** Local-only editor: routing state lives in SQLite, never in Zustand persist. */
export function RoutingEditor() {
  const setNotice = useAppStore((store) => store.setNotice);
  const [profiles, setProfiles] = useState<RoutingProfile[]>([]);
  const [dialog, setDialog] = useState<DialogState | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);

  const load = async () => {
    try {
      const rows = await invoke("routing_profile_list");
      setProfiles(rows);
    } catch {
      setNotice("Could not load routing profiles", "error");
    }
  };

  useEffect(() => {
    let active = true;
    void invoke("routing_profile_list")
      .then((rows) => {
        if (active) setProfiles(rows);
      })
      .catch(() => {
        if (active) setNotice("Could not load routing profiles", "error");
      });
    return () => {
      active = false;
    };
  }, [setNotice]);

  /** One command selects or clears the active profile; no second command. */
  const setActive = async (id: string, activate: boolean) => {
    setBusyId(id);
    try {
      await invoke("routing_profile_activate", { id, activate });
      await load();
    } catch {
      setNotice("Could not activate routing profile", "error");
    } finally {
      setBusyId(null);
    }
  };

  const remove = async (id: string) => {
    setBusyId(id);
    try {
      await invoke("routing_profile_remove", { id });
      await load();
    } catch {
      setNotice("Could not remove routing profile", "error");
    } finally {
      setBusyId(null);
    }
  };

  const editedProfile =
    dialog?.mode === "edit"
      ? (profiles.find((profile) => profile.id === dialog.profileId) ?? null)
      : null;

  return (
    <Card scrollableBody>
      <CardHeader>
        <CardTitle>Routing profiles</CardTitle>
        <Button onClick={() => setDialog({ mode: "add", profileId: null })}>
          Add profile
        </Button>
      </CardHeader>
      <CardContent>
        {profiles.length === 0 ? (
          <p className="text-sm text-muted-foreground">No routing profiles yet.</p>
        ) : (
          <ul className="flex flex-col gap-2">
            {profiles.map((profile) => (
              <li
                key={profile.id}
                className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-border px-3 py-2"
              >
                <span className="font-medium">{profile.name}</span>
                <div className="flex flex-wrap items-center gap-2">
                  <Switch
                    aria-label={`Enable ${profile.name}`}
                    checked={profile.isActive}
                    disabled={busyId === profile.id}
                    onCheckedChange={(checked) => void setActive(profile.id, checked)}
                  />
                  <Button
                    variant="secondary"
                    aria-label={`Edit ${profile.name}`}
                    onClick={() =>
                      setDialog({ mode: "edit", profileId: profile.id })
                    }
                  >
                    Edit
                  </Button>
                  <Button
                    variant="danger"
                    aria-label={`Delete ${profile.name}`}
                    disabled={busyId === profile.id}
                    onClick={() => void remove(profile.id)}
                  >
                    Delete
                  </Button>
                </div>
              </li>
            ))}
          </ul>
        )}
      </CardContent>

      <RoutingProfileDialog
        key={dialog ? `${dialog.mode}:${dialog.profileId ?? "new"}` : "closed"}
        open={dialog !== null}
        mode={dialog?.mode ?? "add"}
        profile={editedProfile}
        onClose={() => setDialog(null)}
        onSaved={() => {
          setDialog(null);
          void load();
        }}
      />
    </Card>
  );
}
