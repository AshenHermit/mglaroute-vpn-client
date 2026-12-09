import { type Settings, type SettingsPatch } from "@mglaroute/contracts";
import { useEffect, useState } from "react";
import { Button } from "../../components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "../../components/ui/card";
import { Input } from "../../components/ui/input";
import { Switch } from "../../components/ui/switch";
import { invoke } from "../../lib/invoke";
import { useAppStore } from "../../stores/app.store";

type BooleanField =
  | "autoRefetchEnabled"
  | "autoTestEnabled"
  | "testCurrentServerEnabled"
  | "autoReconnectEnabled"
  | "systemProxyEnabled"
  | "reconnectInstantOnFailedTest";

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

type TextField = "pingUrl" | "proxyExclusions";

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
    <label className="flex min-h-11 min-w-0 items-center gap-2 text-sm text-foreground">
      <Switch checked={checked} aria-label={label} onCheckedChange={onCheckedChange} />
      <span>{label}</span>
    </label>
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
    void persist({ [field]: checked }).then((success) => {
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
        <CardTitle>Settings</CardTitle>
      </CardHeader>
      <CardContent className="overflow-y-auto max-h-full">
        <div className="@container">
          <div className="grid gap-4 @lg:grid-cols-2">
          <SettingSwitch
            checked={form.autoRefetchEnabled}
            label="Auto refetch enabled"
            onCheckedChange={toggle("autoRefetchEnabled")}
          />
          <SettingSwitch
            checked={form.autoTestEnabled}
            label="Auto test enabled"
            onCheckedChange={toggle("autoTestEnabled")}
          />
          <SettingSwitch
            checked={form.testCurrentServerEnabled}
            label="Test current server"
            onCheckedChange={toggle("testCurrentServerEnabled")}
          />
          <SettingSwitch
            checked={form.autoReconnectEnabled}
            label="Auto reconnect enabled"
            onCheckedChange={toggle("autoReconnectEnabled")}
          />
          <SettingSwitch
            checked={form.reconnectInstantOnFailedTest}
            label="Reconnect instantly on failed test"
            onCheckedChange={toggle("reconnectInstantOnFailedTest")}
          />
          <SettingSwitch
            checked={form.systemProxyEnabled}
            label="System proxy enabled"
            onCheckedChange={toggle("systemProxyEnabled")}
          />

          <NumberInput
            label="Test interval (minutes)"
            placeholder="e.g. 15 minutes"
            value={numberValue("testIntervalMinutes")}
            onChange={setNumber("testIntervalMinutes")}
          />
          <NumberInput
            label="Current server probe interval (seconds)"
            placeholder="e.g. 30 seconds"
            value={numberValue("testCurrentServerIntervalSeconds")}
            onChange={setNumber("testCurrentServerIntervalSeconds")}
            min={1}
            max={86400}
            disabled={!form.testCurrentServerEnabled}
          />
          <NumberInput
            label="Test timeout (ms)"
            placeholder="e.g. 2000 ms"
            value={numberValue("testTimeoutMs")}
            onChange={setNumber("testTimeoutMs")}
          />
          <NumberInput
            label="Service body bytes"
            placeholder="32768"
            hint="0 disables body read"
            value={numberValue("serviceProbeBodyBytes")}
            onChange={setNumber("serviceProbeBodyBytes")}
            min={0}
            max={1048576}
          />
          <NumberInput
            label="Test concurrency"
            placeholder="1-20"
            value={numberValue("testConcurrency")}
            onChange={setNumber("testConcurrency")}
            min={1}
            max={20}
          />
          <NumberInput
            label="Reconnect cooldown (seconds)"
            placeholder="e.g. 60 seconds"
            value={numberValue("reconnectCooldownSeconds")}
            onChange={setNumber("reconnectCooldownSeconds")}
          />
          <NumberInput
            label="Local proxy port"
            placeholder="e.g. 1080"
            value={numberValue("localProxyPort")}
            onChange={setNumber("localProxyPort")}
          />
          <div>
            <label htmlFor="ping-url" className="mb-1 block text-xs text-muted-foreground">
              Ping URL
            </label>
            <Input
              id="ping-url"
              className="min-w-0"
              placeholder="https://www.google.com/generate_204"
              value={form.pingUrl}
              onChange={(event) => setText("pingUrl")(event.target.value)}
            />
          </div>
          <div>
            <label htmlFor="proxy-exclusions" className="mb-1 block text-xs text-muted-foreground">
              Proxy exclusions
            </label>
            <Input
              id="proxy-exclusions"
              className="min-w-0"
              value={form.proxyExclusions}
              onChange={(event) => setText("proxyExclusions")(event.target.value)}
              placeholder="localhost;127.0.0.1"
            />
          </div>
          </div>
        </div>
        <Button className="mt-4 shrink-0" onClick={() => void saveAll()}>
          Save settings
        </Button>
      </CardContent>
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
}: {
  label: string;
  value: number | string;
  onChange: (value: string) => void;
  placeholder?: string;
  hint?: string;
  min?: number;
  max?: number;
  disabled?: boolean;
}) {
  const id = label.toLowerCase().replace(/[^a-z0-9]+/g, "-");
  return (
    <div>
      <label htmlFor={id} className="mb-1 block text-xs text-muted-foreground">
        {label}
      </label>
      <Input
        id={id}
        className="min-w-0"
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
