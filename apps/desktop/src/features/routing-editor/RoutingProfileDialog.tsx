import type { RoutingProfile, RoutingRule } from "@mglaroute/contracts";
import { useCallback, useEffect, useState } from "react";
import { Button } from "../../components/ui/button";
import {
  Carousel,
  CarouselContent,
  CarouselItem,
  CarouselNext,
  CarouselPrevious,
  type CarouselApi,
} from "../../components/ui/carousel";
import { Dialog } from "../../components/ui/dialog";
import { Select, Textarea } from "../../components/ui/field";
import { Input } from "../../components/ui/input";
import { Switch } from "../../components/ui/switch";
import { invoke } from "../../lib/invoke";
import { useAppStore } from "../../stores/app.store";

type Outbound = RoutingRule["outbound"];
type CatchAllOutbound = RoutingProfile["catchAllOutbound"];

const OUTBOUNDS: Outbound[] = ["proxy", "direct", "block"];
const CATCH_ALL_OUTBOUNDS: CatchAllOutbound[] = ["proxy", "direct"];

type RuleDraft = {
  /** Stable local key; `ruleId` is `null` for a rule new to this dialog. */
  key: string;
  ruleId: string | null;
  remark: string;
  enabled: boolean;
  outbound: Outbound;
  domains: string;
  ips: string;
};

export type RoutingProfileDialogProps = {
  open: boolean;
  mode: "add" | "edit";
  profile: RoutingProfile | null;
  onClose: () => void;
  onSaved: () => void;
};

let draftSeq = 0;

const splitEntries = (text: string): string[] =>
  text
    .split(/[\n,]+/)
    .map((entry) => entry.trim())
    .filter((entry) => entry.length > 0);

const ruleDraft = (rule: RoutingRule): RuleDraft => ({
  key: rule.id,
  ruleId: rule.id,
  remark: rule.remark,
  enabled: rule.enabled,
  outbound: rule.outbound,
  domains: rule.domains.join("\n"),
  ips: rule.ips.join("\n"),
});

const emptyDraft = (): RuleDraft => {
  draftSeq += 1;
  return {
    key: `draft-${draftSeq}`,
    ruleId: null,
    remark: "",
    enabled: true,
    outbound: "proxy",
    domains: "",
    ips: "",
  };
};

const sameRule = (before: RuleDraft, after: RuleDraft): boolean =>
  before.remark === after.remark &&
  before.enabled === after.enabled &&
  before.outbound === after.outbound &&
  before.domains === after.domains &&
  before.ips === after.ips;

const entryCount = (text: string, label: string): string =>
  `${splitEntries(text).length} ${label}`;

const ruleLabel = (draft: RuleDraft, index: number): string =>
  draft.remark.trim() || `rule ${index + 1}`;

/**
 * Moves saved rules into their dialog order with one `routing_rule_reorder`
 * call per rule that has to move up; unchanged rows are left untouched.
 */
async function reorderRules(profileId: string, order: string[]) {
  const stored = (await invoke("routing_rule_list", { profileId })).map(
    (rule) => rule.id,
  );
  for (let desired = 0; desired < order.length; desired += 1) {
    const id = order[desired];
    if (!id) continue;
    let positionOf = stored.indexOf(id);
    while (positionOf > desired) {
      await invoke("routing_rule_reorder", { id, direction: -1 });
      stored.splice(positionOf, 1);
      stored.splice(positionOf - 1, 0, id);
      positionOf -= 1;
    }
  }
}

/** One Add/Edit modal: profile name plus a rule list and its editor. */
export function RoutingProfileDialog({
  open,
  mode,
  profile,
  onClose,
  onSaved,
}: RoutingProfileDialogProps) {
  const setNotice = useAppStore((store) => store.setNotice);
  const [name, setName] = useState(() => profile?.name ?? "");
  const [catchAllOutbound, setCatchAllOutbound] = useState<CatchAllOutbound>(
    () => profile?.catchAllOutbound ?? "proxy",
  );
  const [drafts, setDrafts] = useState<RuleDraft[]>([]);
  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [carouselApi, setCarouselApi] = useState<CarouselApi | undefined>(undefined);
  const carouselApiRef = useCallback((api: CarouselApi | undefined) => {
    setCarouselApi(api);
  }, []);

  useEffect(() => {
    if (!open || !profile) return;
    let active = true;
    void invoke("routing_rule_list", { profileId: profile.id })
      .then((rules) => {
        if (!active) return;
        const next = rules.map(ruleDraft);
        setDrafts(next);
        setSelectedKey(next[0]?.key ?? null);
      })
      .catch(() => {
        if (active) setNotice("Could not load routing rules", "error");
      });
    return () => {
      active = false;
    };
  }, [open, profile, setNotice]);

  const selectedIndex = drafts.findIndex((draft) => draft.key === selectedKey);
  const selected = selectedIndex >= 0 ? (drafts[selectedIndex] as RuleDraft) : null;

  const patchDraft = (index: number, patch: Partial<RuleDraft>) => {
    setDrafts((current) =>
      current.map((draft, at) => (at === index ? { ...draft, ...patch } : draft)),
    );
  };

  const selectRule = (index: number) => {
    const draft = drafts[index];
    if (!draft) return;
    setSelectedKey(draft.key);
    carouselApi?.scrollTo(index);
  };

  const addRule = () => {
    const draft = emptyDraft();
    setDrafts((current) => [...current, draft]);
    setSelectedKey(draft.key);
  };

  const removeRule = (index: number) => {
    const draft = drafts[index];
    if (!draft) return;
    const rest = drafts.filter((_, at) => at !== index);
    setDrafts(rest);
    if (draft.key === selectedKey) {
      setSelectedKey(rest[Math.min(index, rest.length - 1)]?.key ?? null);
    }
  };

  const moveRule = (index: number, offset: -1 | 1) => {
    const target = index + offset;
    if (index < 0 || target < 0 || target >= drafts.length) return;
    const next = [...drafts];
    const [moved] = next.splice(index, 1);
    if (!moved) return;
    next.splice(target, 0, moved);
    setDrafts(next);
  };

  /** Saved rules persist right away; draft rules only flip local state. */
  const toggleRule = async (index: number) => {
    const draft = drafts[index];
    if (!draft) return;
    const enabled = !draft.enabled;
    patchDraft(index, { enabled });
    if (!draft.ruleId) return;
    try {
      await invoke("routing_rule_update", {
        id: draft.ruleId,
        remark: draft.remark,
        enabled,
        outbound: draft.outbound,
        domains: splitEntries(draft.domains),
        ips: splitEntries(draft.ips),
      });
    } catch {
      setDrafts((current) =>
        current.map((row) => (row.key === draft.key ? { ...row, enabled: draft.enabled } : row)),
      );
      setNotice("Could not update routing rule", "error");
    }
  };

  const save = async () => {
    const trimmedName = name.trim();
    if (!trimmedName) {
      setError("Enter a profile name.");
      return;
    }
    setError(null);
    setSaving(true);
    try {
      let profileId = profile?.id ?? "";
      const saved = new Map<string, RuleDraft>();
      if (profile) {
        await invoke("routing_profile_update", {
          id: profile.id,
          name: trimmedName,
          catchAllOutbound,
        });
        for (const rule of await invoke("routing_rule_list", {
          profileId: profile.id,
        })) {
          saved.set(rule.id, ruleDraft(rule));
        }
        const kept = new Set(
          drafts.flatMap((draft) => (draft.ruleId ? [draft.ruleId] : [])),
        );
        for (const id of saved.keys()) {
          if (!kept.has(id)) await invoke("routing_rule_remove", { id });
        }
      } else {
        profileId = (
          await invoke("routing_profile_create", {
            name: trimmedName,
            catchAllOutbound,
          })
        ).id;
      }
      const order: string[] = [];
      for (const draft of drafts) {
        if (draft.ruleId) {
          const before = saved.get(draft.ruleId);
          if (before && !sameRule(before, draft)) {
            await invoke("routing_rule_update", {
              id: draft.ruleId,
              remark: draft.remark,
              enabled: draft.enabled,
              outbound: draft.outbound,
              domains: splitEntries(draft.domains),
              ips: splitEntries(draft.ips),
            });
          }
          order.push(draft.ruleId);
          continue;
        }
        const rule = await invoke("routing_rule_create", {
          profileId,
          remark: draft.remark,
          enabled: draft.enabled,
          outbound: draft.outbound,
          domains: splitEntries(draft.domains),
          ips: splitEntries(draft.ips),
        });
        order.push(rule.id);
      }
      if (profile) {
        await reorderRules(profile.id, order);
      }
      onSaved();
    } catch {
      setNotice(
        mode === "add"
          ? "Could not add routing profile"
          : "Could not save routing profile",
        "error",
      );
    } finally {
      setSaving(false);
    }
  };

  const ruleSwitch = (draft: RuleDraft, index: number) => (
    <Switch
      size="sm"
      aria-label={`Enable ${ruleLabel(draft, index)}`}
      checked={draft.enabled}
      disabled={saving}
      onCheckedChange={() => void toggleRule(index)}
    />
  );

  const ruleName = (draft: RuleDraft, index: number) => (
    <button
      type="button"
      aria-current={draft.key === selectedKey}
      onClick={() => selectRule(index)}
      className="min-w-0 flex-1 truncate rounded-xl px-3 py-2 text-left text-sm font-medium hover:bg-muted aria-[current=true]:bg-muted"
    >
      {ruleLabel(draft, index)}
    </button>
  );

  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={mode === "add" ? "Add routing profile" : "Edit routing profile"}
      contentClassName="fixed left-1/2 top-1/2 z-50 flex max-h-[90dvh] w-[calc(100vw-2rem)] max-w-5xl -translate-x-1/2 -translate-y-1/2 flex-col gap-3 overflow-hidden rounded-2xl border border-border bg-card p-4 shadow-xl"
    >
      <div className="flex shrink-0 flex-col gap-1">
        <label htmlFor="routing-profile-name" className="text-sm font-medium">
          Name
        </label>
        <Input
          id="routing-profile-name"
          aria-label="Profile name"
          value={name}
          placeholder="Critical services"
          disabled={saving}
          onChange={(event) => setName(event.target.value)}
        />
        <label htmlFor="routing-profile-catch-all" className="text-sm font-medium">
          Default outbound (catch-all)
        </label>
        <Select
          id="routing-profile-catch-all"
          aria-label="Catch-all outbound"
          value={catchAllOutbound}
          disabled={saving}
          onChange={(event) =>
            setCatchAllOutbound(event.target.value as CatchAllOutbound)
          }
        >
          {CATCH_ALL_OUTBOUNDS.map((outbound) => (
            <option key={outbound} value={outbound}>
              {outbound}
            </option>
          ))}
        </Select>
      </div>

      <div className="flex min-h-0 flex-1 flex-col gap-3 md:grid md:grid-cols-[minmax(0,2fr)_minmax(0,3fr)] md:overflow-hidden">
        <div className="flex min-h-0 shrink-0 flex-col gap-2 md:overflow-hidden">
          <ul
            role="list"
            aria-label="Rules"
            className="hidden min-h-0 flex-1 flex-col gap-1 overflow-y-auto md:flex"
          >
            {drafts.map((draft, index) => (
              <li
                key={draft.key}
                aria-current={draft.key === selectedKey}
                className="flex items-center gap-2 rounded-xl p-2 aria-[current=true]:bg-muted"
              >
                {ruleSwitch(draft, index)}
                {ruleName(draft, index)}
                <span className="rounded-md bg-muted px-2 py-0.5 text-xs text-muted-foreground">
                  {draft.outbound}
                </span>
                <span className="text-xs text-muted-foreground">
                  {entryCount(draft.domains, "domains")}
                </span>
                <span className="text-xs text-muted-foreground">
                  {entryCount(draft.ips, "IPs")}
                </span>
              </li>
            ))}
          </ul>

          <div className="md:hidden">
            <Carousel
              role="region"
              aria-label="Rules carousel"
              apiRef={carouselApiRef}
              opts={{ align: "start", containScroll: "trimSnaps" }}
            >
              <CarouselContent className="mx-auto w-[50%]">
                {drafts.map((draft, index) => (
                  <CarouselItem key={draft.key} className="">
                    <div className="flex items-center gap-2 pr-1">
                      {ruleSwitch(draft, index)}
                      {ruleName(draft, index)}
                    </div>
                  </CarouselItem>
                ))}
              </CarouselContent>
              <CarouselPrevious />
              <CarouselNext />
            </Carousel>
          </div>

          <div className="flex flex-wrap gap-2">
            <Button variant="secondary" onClick={addRule} disabled={saving}>
              Add rule
            </Button>
            <Button
              variant="secondary"
              onClick={() => removeRule(selectedIndex)}
              disabled={saving || selectedIndex < 0}
            >
              Remove rule
            </Button>
            <Button
              variant="secondary"
              onClick={() => moveRule(selectedIndex, -1)}
              disabled={saving || selectedIndex <= 0}
            >
              Move up
            </Button>
            <Button
              variant="secondary"
              onClick={() => moveRule(selectedIndex, 1)}
              disabled={saving || selectedIndex < 0 || selectedIndex >= drafts.length - 1}
            >
              Move down
            </Button>
          </div>
        </div>

        {selected ? (
          <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto">
            <label htmlFor="routing-rule-remark" className="text-sm font-medium">
              Remark
            </label>
            <Input
              id="routing-rule-remark"
              aria-label="Remark"
              value={selected.remark}
              placeholder="Private networks"
              disabled={saving}
              onChange={(event) =>
                patchDraft(selectedIndex, { remark: event.target.value })
              }
            />
            <label htmlFor="routing-rule-outbound" className="text-sm font-medium">
              Outbound
            </label>
            <Select
              id="routing-rule-outbound"
              aria-label="Outbound"
              value={selected.outbound}
              disabled={saving}
              onChange={(event) =>
                patchDraft(selectedIndex, {
                  outbound: event.target.value as Outbound,
                })
              }
            >
              {OUTBOUNDS.map((outbound) => (
                <option key={outbound} value={outbound}>
                  {outbound}
                </option>
              ))}
            </Select>
            <label htmlFor="routing-rule-domains" className="text-sm font-medium">
              Domains
            </label>
            <Textarea
              className="field-sizing-content"
              id="routing-rule-domains"
              aria-label="Domains"
              rows={4}
              value={selected.domains}
              placeholder={"geosite:private\nreg.ru"}
              disabled={saving}
              onChange={(event) =>
                patchDraft(selectedIndex, { domains: event.target.value })
              }
            />
            <label htmlFor="routing-rule-ips" className="text-sm font-medium">
              IP / CIDR
            </label>
            <Textarea
              className="field-sizing-content"
              id="routing-rule-ips"
              aria-label="IP / CIDR"
              rows={4}
              value={selected.ips}
              placeholder={"geoip:private\n10.0.0.0/8"}
              disabled={saving}
              onChange={(event) =>
                patchDraft(selectedIndex, { ips: event.target.value })
              }
            />
          </div>
        ) : (
          <p className="min-h-0 flex-1 overflow-y-auto text-sm text-muted-foreground">
            Add a rule to edit it.
          </p>
        )}
      </div>

      {error && (
        <p role="alert" className="shrink-0 text-sm text-destructive">
          {error}
        </p>
      )}

      <div className="flex shrink-0 justify-end gap-2">
        <Button variant="secondary" onClick={onClose} disabled={saving}>
          Cancel
        </Button>
        <Button
          data-testid="save-routing-profile"
          onClick={() => void save()}
          disabled={saving}
        >
          {mode === "add" ? "Add profile" : "Save changes"}
        </Button>
      </div>
    </Dialog>
  );
}
