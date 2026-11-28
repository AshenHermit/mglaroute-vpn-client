import {
  RoutingProfileSchema,
  RoutingRuleSchema,
  type RoutingProfile,
  type RoutingRule,
} from "@mglaroute/contracts";
import { useCallback, useEffect, useState } from "react";
import { Button } from "../../components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "../../components/ui/card";
import {
  Collapsible,
  CollapsiblePanel,
  CollapsibleTrigger,
} from "../../components/ui/collapsible";
import { Dialog } from "../../components/ui/dialog";
import { Input } from "../../components/ui/input";
import { Switch } from "../../components/ui/switch";
import { invoke } from "../../lib/invoke";
import { useAppStore } from "../../stores/app.store";

type Outbound = RoutingRule["outbound"];

type RuleDraft = {
  id: string | null;
  remark: string;
  enabled: boolean;
  outbound: Outbound;
  domains: string[];
  ips: string[];
  createdAt: string;
  updatedAt: string;
};

type RuleModal = {
  profileId: string;
  index: number | null;
  remark: string;
  enabled: boolean;
  outbound: Outbound;
  domains: string;
  ips: string;
};

type ProfileModal = {
  mode: "create" | "rename";
  id: string | null;
  name: string;
};

const emptyRuleModal = (profileId: string): RuleModal => ({
  profileId,
  index: null,
  remark: "",
  enabled: true,
  outbound: "proxy",
  domains: "",
  ips: "",
});

const ruleToDraft = (rule: RoutingRule): RuleDraft => ({
  id: rule.id,
  remark: rule.remark,
  enabled: rule.enabled,
  outbound: rule.outbound,
  domains: [...rule.domains],
  ips: [...rule.ips],
  createdAt: rule.createdAt,
  updatedAt: rule.updatedAt,
});

const ruleToModal = (profileId: string, index: number, rule: RuleDraft): RuleModal => ({
  profileId,
  index,
  remark: rule.remark,
  enabled: rule.enabled,
  outbound: rule.outbound,
  domains: rule.domains.join("\n"),
  ips: rule.ips.join("\n"),
});

const splitEntries = (text: string): string[] =>
  text
    .split(/[\n,]+/)
    .map((entry) => entry.trim())
    .filter((entry) => entry.length > 0);

const reloadRules = async (
  profiles: RoutingProfile[],
  setRulesByProfile: (next: Record<string, RuleDraft[]>) => void,
) => {
  const entries = await Promise.all(
    profiles.map(async (profile) => {
      const rows = await invoke("routing_rule_list", RoutingRuleSchema.array(), {
        profileId: profile.id,
      });
      return [profile.id, rows.map(ruleToDraft)] as const;
    }),
  );
  setRulesByProfile(Object.fromEntries(entries));
};

/** Local-only editor: routing state lives in SQLite, never in Zustand persist. */
export function RoutingEditor() {
  const setNotice = useAppStore((store) => store.setNotice);
  const [profiles, setProfiles] = useState<RoutingProfile[]>([]);
  const [rulesByProfile, setRulesByProfile] = useState<Record<string, RuleDraft[]>>({});
  const [profileModal, setProfileModal] = useState<ProfileModal | null>(null);
  const [ruleModal, setRuleModal] = useState<RuleModal | null>(null);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const rows = await invoke("routing_profile_list", RoutingProfileSchema.array());
      setProfiles(rows);
      await reloadRules(rows, setRulesByProfile);
    } catch {
      setNotice("Could not load routing profiles");
    }
  }, [setNotice]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const confirmProfile = async () => {
    if (!profileModal) return;
    const name = profileModal.name.trim();
    if (!name) {
      setError("Enter a profile name.");
      return;
    }
    setError(null);
    try {
      if (profileModal.mode === "create") {
        await invoke("routing_profile_create", RoutingProfileSchema, { name });
      } else if (profileModal.id) {
        await invoke("routing_profile_update", RoutingProfileSchema, {
          id: profileModal.id,
          name,
        });
      }
      setProfileModal(null);
      await refresh();
    } catch {
      setNotice(
        profileModal.mode === "create"
          ? "Could not create routing profile"
          : "Could not rename routing profile",
      );
    }
  };

  const toggleActivation = async (profile: RoutingProfile, enable: boolean) => {
    try {
      if (enable) {
        await invoke("routing_profile_activate", RoutingProfileSchema, { id: profile.id });
      } else {
        await invoke("routing_profile_deactivate", RoutingProfileSchema.nullable(), {
          id: profile.id,
        });
      }
      await refresh();
    } catch {
      setNotice(
        enable ? "Could not activate routing profile" : "Could not deactivate routing profile",
      );
    }
  };

  const removeProfile = async (profile: RoutingProfile) => {
    try {
      await invoke("routing_profile_remove", RoutingProfileSchema.nullable(), {
        id: profile.id,
      });
      await refresh();
    } catch {
      setNotice("Could not remove routing profile");
    }
  };

  const confirmRule = () => {
    if (!ruleModal) return;
    const remark = ruleModal.remark.trim();
    if (!remark) {
      setError("Enter a rule remark.");
      return;
    }
    const domains = splitEntries(ruleModal.domains);
    const ips = splitEntries(ruleModal.ips);
    if (domains.length === 0 && ips.length === 0) {
      setError("Enter at least one domain or IP.");
      return;
    }
    setError(null);
    const now = new Date().toISOString();
    setRulesByProfile((current) => {
      const rules = [...(current[ruleModal.profileId] ?? [])];
      const next: RuleDraft = {
        id: ruleModal.index === null ? null : (rules[ruleModal.index]?.id ?? null),
        remark,
        enabled: ruleModal.enabled,
        outbound: ruleModal.outbound,
        domains,
        ips,
        createdAt:
          ruleModal.index === null ? now : (rules[ruleModal.index]?.createdAt ?? now),
        updatedAt: now,
      };
      if (ruleModal.index === null) rules.push(next);
      else rules[ruleModal.index] = next;
      return { ...current, [ruleModal.profileId]: rules };
    });
    setRuleModal(null);
  };

  const moveRule = (profileId: string, index: number, direction: -1 | 1) => {
    setRulesByProfile((current) => {
      const rules = [...(current[profileId] ?? [])];
      const target = index + direction;
      if (target < 0 || target >= rules.length) return current;
      [rules[index], rules[target]] = [rules[target]!, rules[index]!];
      return { ...current, [profileId]: rules };
    });
  };

  const saveRules = async (profileId: string) => {
    const drafts = rulesByProfile[profileId] ?? [];
    setError(null);
    try {
      await invoke(
        "routing_rules_replace",
        RoutingRuleSchema.array(),
        {
          profileId,
          rules: drafts.map((draft) => ({
            id: draft.id ?? "",
            profileId,
            remark: draft.remark,
            enabled: draft.enabled,
            outbound: draft.outbound,
            domains: draft.domains,
            ips: draft.ips,
            sort: 0,
            createdAt: draft.createdAt,
            updatedAt: draft.updatedAt,
          })),
        },
      );
      await refresh();
    } catch {
      setNotice("Could not save routing rules");
    }
  };

  return (
    <Card>
      <CardHeader className="flex items-center justify-between gap-2">
        <CardTitle>Routing profiles</CardTitle>
        <Button
          aria-label="Add Profile"
          onClick={() => setProfileModal({ mode: "create", id: null, name: "" })}
        >
          Add Profile
        </Button>
      </CardHeader>
      <CardContent>
        {profiles.length === 0 ? (
          <p className="text-sm text-muted-foreground">No routing profiles yet.</p>
        ) : (
          <ul className="grid min-w-0 gap-3">
            {profiles.map((profile) => {
              const rules = rulesByProfile[profile.id] ?? [];
              return (
                <li key={profile.id}>
                  <article className="min-w-0 rounded-xl border border-border bg-background p-4">
                    <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
                      <div className="flex min-w-0 items-center gap-2">
                        <span className="min-w-0 break-words font-medium">{profile.name}</span>
                        <Button
                          variant="secondary"
                          aria-label={`Rename ${profile.name}`}
                          onClick={() =>
                            setProfileModal({
                              mode: "rename",
                              id: profile.id,
                              name: profile.name,
                            })
                          }
                        >
                          Rename
                        </Button>
                        <Button
                          variant="danger"
                          aria-label={`Delete ${profile.name}`}
                          onClick={() => void removeProfile(profile)}
                        >
                          Delete
                        </Button>
                      </div>
                      <Switch
                        checked={profile.isActive}
                        label={`Activate ${profile.name}`}
                        onCheckedChange={(checked) => void toggleActivation(profile, checked)}
                      />
                    </div>

                    <Collapsible className="mt-2">
                      <CollapsibleTrigger aria-label="Rules">Rules</CollapsibleTrigger>
                      <CollapsiblePanel className="grid gap-2 pt-2">
                        {rules.length === 0 ? (
                          <p className="text-sm text-muted-foreground">No rules in this profile.</p>
                        ) : (
                          rules.map((rule, index) => (
                            <div
                              key={rule.id ?? `draft-${index}`}
                              className="flex min-w-0 flex-wrap items-center gap-2 rounded-md border border-border p-2"
                            >
                              <span className="min-w-0 flex-1 break-words text-sm">
                                {rule.remark}
                              </span>
                              <span className="rounded-md bg-muted px-2 py-1 text-xs">
                                {rule.outbound}
                              </span>
                              <Switch
                                checked={rule.enabled}
                                label={`Enable ${rule.remark}`}
                                onCheckedChange={(checked) =>
                                  setRulesByProfile((current) => ({
                                    ...current,
                                    [profile.id]: (current[profile.id] ?? []).map((item, itemIndex) =>
                                      itemIndex === index ? { ...item, enabled: checked } : item,
                                    ),
                                  }))
                                }
                              />
                              <Button
                                variant="secondary"
                                aria-label={`Edit ${rule.remark}`}
                                onClick={() =>
                                  setRuleModal(ruleToModal(profile.id, index, rule))
                                }
                              >
                                Edit
                              </Button>
                              <Button
                                variant="secondary"
                                aria-label={`Move up ${rule.remark}`}
                                onClick={() => moveRule(profile.id, index, -1)}
                              >
                                Up
                              </Button>
                              <Button
                                variant="secondary"
                                aria-label={`Move down ${rule.remark}`}
                                onClick={() => moveRule(profile.id, index, 1)}
                              >
                                Down
                              </Button>
                              <Button
                                variant="danger"
                                aria-label={`Delete ${rule.remark}`}
                                onClick={() =>
                                  setRulesByProfile((current) => ({
                                    ...current,
                                    [profile.id]: (current[profile.id] ?? []).filter(
                                      (_item, itemIndex) => itemIndex !== index,
                                    ),
                                  }))
                                }
                              >
                                Remove
                              </Button>
                            </div>
                          ))
                        )}
                        <div className="flex flex-wrap gap-2">
                          <Button
                            aria-label="Add Rule"
                            onClick={() => setRuleModal(emptyRuleModal(profile.id))}
                          >
                            Add Rule
                          </Button>
                          <Button
                            aria-label="Save rules"
                            onClick={() => void saveRules(profile.id)}
                          >
                            Save
                          </Button>
                        </div>
                      </CollapsiblePanel>
                    </Collapsible>
                  </article>
                </li>
              );
            })}
          </ul>
        )}

        {error && (
          <p role="alert" className="mt-3 text-sm text-destructive">
            {error}
          </p>
        )}
      </CardContent>

      <Dialog
        open={profileModal !== null}
        onClose={() => setProfileModal(null)}
        title={profileModal?.mode === "rename" ? "Rename routing profile" : "Add routing profile"}
      >
        <label htmlFor="routing-profile-name" className="mb-1 block text-xs text-muted-foreground">
          Profile name
        </label>
        <Input
          id="routing-profile-name"
          value={profileModal?.name ?? ""}
          onChange={(event) =>
            setProfileModal((current) =>
              current ? { ...current, name: event.target.value } : current,
            )
          }
          placeholder="Bypass local"
        />
        <div className="mt-4 flex gap-2">
          <Button aria-label="Confirm profile" onClick={() => void confirmProfile()}>
            Confirm
          </Button>
          <Button variant="secondary" onClick={() => setProfileModal(null)}>
            Cancel
          </Button>
        </div>
      </Dialog>

      <Dialog
        open={ruleModal !== null}
        onClose={() => setRuleModal(null)}
        title={ruleModal?.index === null ? "Add routing rule" : "Edit routing rule"}
      >
        <div className="grid gap-3">
          <div>
            <label htmlFor="routing-rule-remark" className="mb-1 block text-xs text-muted-foreground">
              Remark
            </label>
            <Input
              id="routing-rule-remark"
              value={ruleModal?.remark ?? ""}
              onChange={(event) =>
                setRuleModal((current) =>
                  current ? { ...current, remark: event.target.value } : current,
                )
              }
            />
          </div>
          <div>
            <label htmlFor="routing-rule-outbound" className="mb-1 block text-xs text-muted-foreground">
              Outbound
            </label>
            <select
              id="routing-rule-outbound"
              className="w-full min-h-11 rounded-md border border-border bg-background px-3 py-2 text-sm"
              value={ruleModal?.outbound ?? "proxy"}
              onChange={(event) =>
                setRuleModal((current) =>
                  current
                    ? { ...current, outbound: event.target.value as Outbound }
                    : current,
                )
              }
            >
              <option value="proxy">proxy</option>
              <option value="direct">direct</option>
              <option value="block">block</option>
            </select>
          </div>
          <div>
            <label htmlFor="routing-rule-domains" className="mb-1 block text-xs text-muted-foreground">
              Domains
            </label>
            <textarea
              id="routing-rule-domains"
              className="w-full min-h-11 rounded-md border border-border bg-background px-3 py-2 text-sm"
              rows={3}
              value={ruleModal?.domains ?? ""}
              onChange={(event) =>
                setRuleModal((current) =>
                  current ? { ...current, domains: event.target.value } : current,
                )
              }
            />
          </div>
          <div>
            <label htmlFor="routing-rule-ips" className="mb-1 block text-xs text-muted-foreground">
              IP / CIDR
            </label>
            <textarea
              id="routing-rule-ips"
              className="w-full min-h-11 rounded-md border border-border bg-background px-3 py-2 text-sm"
              rows={3}
              value={ruleModal?.ips ?? ""}
              onChange={(event) =>
                setRuleModal((current) =>
                  current ? { ...current, ips: event.target.value } : current,
                )
              }
            />
          </div>
          <Switch
            checked={ruleModal?.enabled ?? true}
            label="Enabled"
            onCheckedChange={(checked) =>
              setRuleModal((current) => (current ? { ...current, enabled: checked } : current))
            }
          />
          <div className="flex gap-2">
            <Button aria-label="Confirm rule" onClick={confirmRule}>
              Confirm
            </Button>
            <Button variant="secondary" onClick={() => setRuleModal(null)}>
              Cancel
            </Button>
          </div>
        </div>
      </Dialog>
    </Card>
  );
}
