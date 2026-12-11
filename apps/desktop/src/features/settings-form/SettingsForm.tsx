import { type Settings, type SettingsPatch } from "@mglaroute/contracts";
import { useEffect, useState, type ReactNode } from "react";
import { Button } from "../../components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "../../components/ui/card";
import { Input } from "../../components/ui/input";
import { Switch } from "../../components/ui/switch";
import { invoke } from "../../lib/invoke";
import { useAppStore } from "../../stores/app.store";
import {
  SERVICE_PROBE_FIELD_LABELS,
  serviceProbeTogglePatch,
} from "./service-probe-fields";

type BooleanField =
  | "autoRefetchEnabled"
  | "autoTestEnabled"
  | "testCurrentServerEnabled"
  | "autoReconnectEnabled"
  | "systemProxyEnabled"
  | "reconnectInstantOnFailedTest"
  | "serviceDeepProbeEnabled";

// `refetchIntervalMinutes` stays in the settings contract/storage but is not
// surfaced here: refetch cadence is per subscription (`autoRefetchMinutes`).
type NumberField =
  | "testIntervalMinutes"
  | "testCurrentServerIntervalSeconds"
  | "testTimeoutMs"
  | "serviceProbeBodyBytes"
  | "testConcurrency"
  | "reconnectCooldownSeconds"
  | "localProxyPort";

const NUMBER_FIELDS: readonly NumberField[] = [
  "testIntervalMinutes",
  "testCurrentServerIntervalSeconds",
  "testTimeoutMs",
  "serviceProbeBodyBytes",
  "testConcurrency",
  "reconnectCooldownSeconds",
  "localProxyPort",
];

type TextField = "pingUrl" | "proxyExclusions" | "serviceSuccessStatusCodes";

function slug(value: string): string {
  return value.toLowerCase().replace(/[^a-z0-9]+/g, "-");
}

function SettingGroup({ title, children }: { title: string; children: ReactNode }) {
  return (
    <Card>
      <CardHeader className="mb-3">
        <CardTitle>{title}</CardTitle>
      </CardHeader>
      <CardContent>{children}</CardContent>
    </Card>
  );
}

function SettingRow({
  title,
  description,
  children,
  htmlFor,
}: {
  title: string;
  description: string;
  children: ReactNode;
  htmlFor?: string;
}) {
  return (
    <div
      data-slot="setting-row"
      data-setting={htmlFor ?? slug(title)}
      className="grid gap-3 border-b border-border py-3 first:pt-0 last:border-b-0 @lg:grid-cols-2 @lg:items-center"
    >
      <div className="min-w-0">
        {htmlFor ? (
          <label htmlFor={htmlFor} className="block text-sm font-semibold text-foreground">
            {title}
          </label>
        ) : (
          <p className="text-sm font-semibold text-foreground">{title}</p>
        )}
        <CardDescription className="mt-1">{description}</CardDescription>
      </div>
      <div className="flex min-w-0 flex-wrap items-center justify-end gap-2">
        {children}
      </div>
    </div>
  );
}

function SettingSwitch({
  checked,
  label,
  onCheckedChange,
}: {
  checked: boolean;
  label: string;
  onCheckedChange: (checked: boolean) => void;
}) {
  return (
    <Switch
      checked={checked}
      aria-label={label}
      onCheckedChange={onCheckedChange}
    />
  );
}

export function SettingsForm() {
  const setSettings = useAppStore((store) => store.setSettings);
  const setNotice = useAppStore((store) => store.setNotice);
  const [form, setForm] = useState<Settings | null>(null);
  const [drafts, setDrafts] = useState<Partial<Record<NumberField, string>>>({});
  const [loadFailed, setLoadFailed] = useState(false);

  useEffect(() => {
    let active = true;
    void invoke("settings_get")
      .then((settings) => {
        if (active) {
          setForm(settings);
          setLoadFailed(false);
        }
      })
      .catch(() => {
        if (active) {
          setLoadFailed(true);
          setNotice("Could not load settings");
        }
      });
    return () => {
      active = false;
    };
  }, [setNotice]);

  const reload = () => {
    setLoadFailed(false);
    setForm(null);
    setDrafts({});
    void invoke("settings_get")
      .then((settings) => setForm(settings))
      .catch(() => {
        setLoadFailed(true);
        setNotice("Could not load settings");
      });
  };

  const persist = async (patch: SettingsPatch) => {
    try {
      const saved = await invoke("settings_update", patch);
      setForm(saved);
      setSettings(saved);
      return true;
    } catch {
      setNotice("Could not save settings");
      return false;
    }
  };

  const saveAll = async () => {
    if (!form) return;
    const patch: SettingsPatch = { ...form };
    for (const field of NUMBER_FIELDS) {
      const draft = drafts[field];
      if (draft !== undefined && Number.isNaN(Number.parseInt(draft, 10))) {
        delete patch[field];
      }
    }
    if (await persist(patch)) setDrafts({});
  };

  if (loadFailed) {
    return (
      <Card>
        <CardHeader>
          <CardTitle>Settings</CardTitle>
        </CardHeader>
        <CardContent>
          <p role="alert" className="text-sm text-destructive">
            Could not load settings. Try again once other operations finish.
          </p>
          <Button className="mt-3" onClick={reload}>
            Retry
          </Button>
        </CardContent>
      </Card>
    );
  }

  if (!form) {
    return <p className="text-sm text-muted-foreground">Loading settings…</p>;
  }

  const toggle = (field: BooleanField) => (checked: boolean) => {
    const rollbackValue = form[field];
    setForm((current) => (current ? { ...current, [field]: checked } : current));
    const patch =
      field === "serviceDeepProbeEnabled"
        ? serviceProbeTogglePatch(checked)
        : { [field]: checked };
    void persist(patch).then((success) => {
      if (!success) {
        setForm((current) =>
          current ? { ...current, [field]: rollbackValue } : current,
        );
      }
    });
  };

  const setNumber = (field: NumberField) => (value: string) => {
    setDrafts((previous) => ({ ...previous, [field]: value }));
    const parsed = Number.parseInt(value, 10);
    if (Number.isNaN(parsed)) return;
    setForm((current) => (current ? { ...current, [field]: parsed } : current));
  };

  const setText = (field: TextField) => (value: string) => {
    setForm((current) => (current ? { ...current, [field]: value } : current));
  };

  const numberValue = (field: NumberField) => drafts[field] ?? String(form[field]);

  return (
    <Card className="max-h-full grid grid-rows-[auto_1fr]">
      <CardHeader>
        <div>
          <CardTitle>Settings</CardTitle>
          <CardDescription className="mt-1">
            Configure fetching, testing and connection behaviour.
          </CardDescription>
        </div>
      </CardHeader>
      <CardContent className="overflow-y-auto max-h-full">
        <div className="@container flex flex-col gap-4">
          <SettingGroup title="Subscriptions">
            <SettingRow
              title="Auto refetch enabled"
              description="Fetch enabled subscriptions on their configured schedule."
            >
              <SettingSwitch
                checked={form.autoRefetchEnabled}
                label="Auto refetch enabled"
                onCheckedChange={toggle("autoRefetchEnabled")}
              />
            </SettingRow>
          </SettingGroup>

          <SettingGroup title="Testing">
            <SettingRow
              title="Automatic testing"
              description="Probe servers on a timer and sort by measured delay."
            >
              <SettingSwitch
                checked={form.autoTestEnabled}
                label="Auto test enabled"
                onCheckedChange={toggle("autoTestEnabled")}
              />
              <NumberInput
                label="Test interval (minutes)"
                ariaLabel="Test interval (minutes)"
                placeholder="e.g. 15 minutes"
                value={numberValue("testIntervalMinutes")}
                onChange={setNumber("testIntervalMinutes")}
              />
            </SettingRow>
            <SettingRow
              title="Test current server"
              description="Keep probing the active connection while it stays up."
            >
              <SettingSwitch
                checked={form.testCurrentServerEnabled}
                label="Test current server"
                onCheckedChange={toggle("testCurrentServerEnabled")}
              />
              <NumberInput
                label="Current server probe interval (seconds)"
                ariaLabel="Current server probe interval (seconds)"
                placeholder="e.g. 30 seconds"
                value={numberValue("testCurrentServerIntervalSeconds")}
                onChange={setNumber("testCurrentServerIntervalSeconds")}
                min={1}
                max={86400}
                disabled={!form.testCurrentServerEnabled}
              />
            </SettingRow>
            <SettingRow
              title="Test timeout (ms)"
              description="Maximum time for each delay or service check."
              htmlFor={slug("Test timeout (ms)")}
            >
              <NumberInput
                label="Test timeout (ms)"
                placeholder="e.g. 2000 ms"
                value={numberValue("testTimeoutMs")}
                onChange={setNumber("testTimeoutMs")}
              />
            </SettingRow>
            <SettingRow
              title={SERVICE_PROBE_FIELD_LABELS.deepProbeEnabled}
              description="When off, service URLs are checked by HTTP status only"
            >
              <SettingSwitch
                checked={form.serviceDeepProbeEnabled}
                label={SERVICE_PROBE_FIELD_LABELS.deepProbeEnabled}
                onCheckedChange={toggle("serviceDeepProbeEnabled")}
              />
            </SettingRow>
            <SettingRow
              title={SERVICE_PROBE_FIELD_LABELS.bodyBytes}
              description="Required response body bytes for a service check; 0 disables body read."
              htmlFor={slug(SERVICE_PROBE_FIELD_LABELS.bodyBytes)}
            >
              <NumberInput
                label={SERVICE_PROBE_FIELD_LABELS.bodyBytes}
                placeholder="32768"
                hint="Per-URL custom bytes override this"
                value={numberValue("serviceProbeBodyBytes")}
                onChange={setNumber("serviceProbeBodyBytes")}
                min={0}
                max={1048576}
              />
            </SettingRow>
            <SettingRow
              title={SERVICE_PROBE_FIELD_LABELS.successCodes}
              description="Accepted status codes for service profile checks only."
              htmlFor="service-success-status-codes"
            >
              <div className="flex min-w-0 flex-col">
                <Input
                  id="service-success-status-codes"
                  className="min-w-0"
                  value={form.serviceSuccessStatusCodes}
                  onChange={(event) => setText("serviceSuccessStatusCodes")(event.target.value)}
                  placeholder="200,204,301,302"
                />
                <p className="mt-1 text-xs text-muted-foreground">
                  Comma-separated, empty = any 2xx
                  <br />
                  Per-URL custom codes override this
                </p>
              </div>
            </SettingRow>
            <SettingRow
              title="Test concurrency"
              description="Temporary probe cores to run in parallel, from 1 to 20."
              htmlFor={slug("Test concurrency")}
            >
              <NumberInput
                label="Test concurrency"
                placeholder="1-20"
                value={numberValue("testConcurrency")}
                onChange={setNumber("testConcurrency")}
                min={1}
                max={20}
              />
            </SettingRow>
          </SettingGroup>

          <SettingGroup title="Connection">
            <SettingRow
              title="Automatic reconnect"
              description="Switch to the best passing server after each test cycle."
            >
              <SettingSwitch
                checked={form.autoReconnectEnabled}
                label="Auto reconnect enabled"
                onCheckedChange={toggle("autoReconnectEnabled")}
              />
              <NumberInput
                label="Reconnect cooldown (seconds)"
                ariaLabel="Reconnect cooldown (seconds)"
                placeholder="e.g. 60 seconds"
                value={numberValue("reconnectCooldownSeconds")}
                onChange={setNumber("reconnectCooldownSeconds")}
              />
            </SettingRow>
            <SettingRow
              title="Reconnect instantly on failed test"
              description="Main gate for repeated automatic recovery and failed-server switching. Disabled leaves a failed current server in place."
            >
              <SettingSwitch
                checked={form.reconnectInstantOnFailedTest}
                label="Reconnect instantly on failed test"
                onCheckedChange={toggle("reconnectInstantOnFailedTest")}
              />
            </SettingRow>
            <SettingRow
              title="System proxy"
              description="Route applications through the local proxy when connected."
            >
              <SettingSwitch
                checked={form.systemProxyEnabled}
                label="System proxy enabled"
                onCheckedChange={toggle("systemProxyEnabled")}
              />
              <NumberInput
                label="Local proxy port"
                ariaLabel="Local proxy port"
                placeholder="e.g. 1080"
                value={numberValue("localProxyPort")}
                onChange={setNumber("localProxyPort")}
              />
            </SettingRow>
            <SettingRow
              title="Ping URL"
              description="Endpoint used to measure real delay through a proxy."
              htmlFor="ping-url"
            >
              <Input
                id="ping-url"
                className="min-w-0"
                placeholder="https://www.google.com/generate_204"
                value={form.pingUrl}
                onChange={(event) => setText("pingUrl")(event.target.value)}
              />
            </SettingRow>
            <SettingRow
              title="Proxy exclusions"
              description="Hosts and networks that bypass the system proxy."
              htmlFor="proxy-exclusions"
            >
              <Input
                id="proxy-exclusions"
                className="min-w-0"
                value={form.proxyExclusions}
                onChange={(event) => setText("proxyExclusions")(event.target.value)}
                placeholder="localhost;127.0.0.1"
              />
            </SettingRow>
          </SettingGroup>
        </div>
      </CardContent>
      <div className="flex justify-end"><Button className="mt-4 shrink-0" onClick={() => void saveAll()}>
        Save settings
      </Button></div>
    </Card>
  );
}

function NumberInput({
  label,
  value,
  onChange,
  placeholder,
  hint,
  min = 0,
  max,
  disabled = false,
  ariaLabel,
}: {
  label: string;
  value: number | string;
  onChange: (value: string) => void;
  placeholder?: string;
  hint?: string;
  min?: number;
  max?: number;
  disabled?: boolean;
  ariaLabel?: string;
}) {
  const id = slug(label);
  return (
    <div className="flex min-w-0 flex-col">
      <Input
        id={id}
        className="w-36 min-w-0"
        aria-label={ariaLabel}
        type="number"
        min={min}
        max={max}
        disabled={disabled}
        placeholder={placeholder}
        value={value}
        onChange={(event) => onChange(event.target.value)}
      />
      {hint ? <p className="mt-1 text-xs text-muted-foreground">{hint}</p> : null}
    </div>
  );
}
