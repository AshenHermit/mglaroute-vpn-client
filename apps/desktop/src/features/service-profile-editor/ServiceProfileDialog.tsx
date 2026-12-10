import { DEFAULT_SETTINGS, type ServiceProfile } from "@mglaroute/contracts";
import { useState } from "react";
import { Button } from "../../components/ui/button";
import { Dialog } from "../../components/ui/dialog";
import { Input } from "../../components/ui/input";
import { Switch } from "../../components/ui/switch";
import { invoke } from "../../lib/invoke";
import { useAppStore } from "../../stores/app.store";
import {
  draftToServiceTestUrl,
  makeServiceTestUrlDraft,
  serviceTestUrlToDraft,
  type ServiceTestUrlDraft,
} from "./service-test-urls";

export type ServiceProfileDialogProps = {
  open: boolean;
  mode: "add" | "edit";
  profile: ServiceProfile | null;
  onClose: () => void;
  onSaved: (saved: ServiceProfile) => void;
};

export function ServiceProfileDialog({
  open,
  mode,
  profile,
  onClose,
  onSaved,
}: ServiceProfileDialogProps) {
  const setNotice = useAppStore((store) => store.setNotice);
  const [name, setName] = useState(() => profile?.name ?? "");
  const [drafts, setDrafts] = useState<ServiceTestUrlDraft[]>(() =>
    profile
      ? profile.testUrls.map(serviceTestUrlToDraft)
      : [makeServiceTestUrlDraft()],
  );
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const patchDraft = (index: number, patch: Partial<ServiceTestUrlDraft>) => {
    setDrafts((current) =>
      current.map((draft, i) => (i === index ? { ...draft, ...patch } : draft)),
    );
  };

  const save = async () => {
    if (saving) return;
    const trimmedName = name.trim();
    if (!trimmedName) {
      setError("Enter a profile name.");
      return;
    }
    const filled = drafts.filter((draft) => draft.url.trim().length > 0);
    if (filled.length === 0) {
      setError("Add at least one test URL.");
      return;
    }
    setError(null);
    const testUrls = filled.map(draftToServiceTestUrl);
    setSaving(true);
    try {
      const saved =
        mode === "add"
          ? await invoke("service_profile_create", { name: trimmedName, testUrls })
          : await invoke("service_profile_update", {
              id: profile!.id,
              name: trimmedName,
              testUrls,
            });
      onSaved(saved);
      onClose();
    } catch {
      setNotice(
        mode === "add"
          ? "Could not add service profile"
          : "Could not update service profile",
        "error",
      );
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog
      open={open}
      title={mode === "add" ? "Add service profile" : "Edit service profile"}
      onClose={onClose}
    >
      <div className="space-y-4">
        <div>
          <label htmlFor="profile-name" className="mb-1 block text-xs text-muted-foreground">
            Profile name
          </label>
          <Input
            id="profile-name"
            data-testid="profile-name"
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder="Critical services"
          />
        </div>

        <div className="space-y-3">
          {drafts.map((draft, index) => (
            <div key={index} className="space-y-2 rounded-xl border border-border p-3">
              <div className="flex items-center gap-2">
                <Input
                  aria-label={`Test URL ${index + 1}`}
                  data-testid={`service-url-${index}`}
                  type="url"
                  value={draft.url}
                  onChange={(event) => patchDraft(index, { url: event.target.value })}
                  placeholder="https://example.com/health"
                />
                <Button
                  variant="secondary"
                  onClick={() =>
                    setDrafts((current) => current.filter((_, i) => i !== index))
                  }
                >
                  Remove
                </Button>
              </div>
              <div className="flex flex-wrap items-center gap-4">
                <label className="flex items-center gap-2 text-sm">
                  <Switch
                    checked={draft.deepProbe}
                    onCheckedChange={(checked) => patchDraft(index, { deepProbe: checked })}
                    aria-label={`Deep probe ${index + 1}`}
                  />
                  Deep probe
                </label>
                <label className="flex items-center gap-2 text-sm">
                  <Switch
                    checked={draft.customBytes}
                    onCheckedChange={(checked) =>
                      patchDraft(index, {
                        customBytes: checked,
                        bodyBytes:
                          checked && draft.bodyBytes.trim().length === 0
                            ? String(DEFAULT_SETTINGS.serviceProbeBodyBytes)
                            : draft.bodyBytes,
                      })
                    }
                    aria-label={`Custom bytes ${index + 1}`}
                  />
                  Custom bytes
                </label>
                <label className="flex items-center gap-2 text-sm">
                  <Switch
                    checked={draft.customSuccessCodes}
                    onCheckedChange={(checked) =>
                      patchDraft(index, {
                        customSuccessCodes: checked,
                        successCodes:
                          checked && draft.successCodes.trim().length === 0
                            ? DEFAULT_SETTINGS.serviceSuccessStatusCodes
                            : draft.successCodes,
                      })
                    }
                    aria-label={`Custom codes ${index + 1}`}
                  />
                  Custom codes
                </label>
              </div>
              {draft.customBytes && (
                <Input
                  aria-label={`Body bytes ${index + 1}`}
                  data-testid={`service-bytes-${index}`}
                  type="number"
                  min={0}
                  max={1_048_576}
                  value={draft.bodyBytes}
                  onChange={(event) => patchDraft(index, { bodyBytes: event.target.value })}
                  placeholder={String(DEFAULT_SETTINGS.serviceProbeBodyBytes)}
                />
              )}
              {draft.customSuccessCodes && (
                <Input
                  aria-label={`Success codes ${index + 1}`}
                  data-testid={`service-custom-codes-${index}`}
                  value={draft.successCodes}
                  onChange={(event) =>
                    patchDraft(index, { successCodes: event.target.value })
                  }
                  placeholder={DEFAULT_SETTINGS.serviceSuccessStatusCodes || "200,204"}
                />
              )}
            </div>
          ))}
        </div>

        <Button
          variant="secondary"
          onClick={() => setDrafts((current) => [...current, makeServiceTestUrlDraft()])}
        >
          Add URL
        </Button>

        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}

        <div className="flex justify-end gap-2">
          <Button variant="secondary" onClick={onClose} disabled={saving}>
            Cancel
          </Button>
          <Button data-testid="save-service-profile" onClick={() => void save()} disabled={saving}>
            {mode === "add" ? "Add profile" : "Save changes"}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
