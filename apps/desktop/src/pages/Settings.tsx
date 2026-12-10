import { Card } from "@/components/ui/card";
import { Tabs, TabsList, TabsTrigger, TabsContent, TabsContents, TabsHighlight, TabsHighlightItem } from "../components/ui/tabs";
import { RoutingEditor } from "../features/routing-editor/RoutingEditor";
import { ServiceProfileEditor } from "../features/service-profile-editor/ServiceProfileEditor";
import { SettingsForm } from "../features/settings-form/SettingsForm";
import { SubscriptionList } from "../features/subscription-list/SubscriptionList";
import { UpdatePanel } from "../features/updates/UpdatePanel";
import { useUiStore, type SettingsTab } from "../stores/ui.store";

const tabs: ReadonlyArray<{ value: SettingsTab; label: string }> = [
  { value: "subscriptions", label: "Subscriptions" },
  { value: "serviceProfiles", label: "Service profiles" },
  { value: "routing", label: "Routing" },
  { value: "settings", label: "Settings" },
  { value: "updates", label: "Updates" },
];

/** Settings is a center-zone page: rail and bottom navigation stay mounted. */
export default function Settings({ mobile }: { mobile: boolean }) {
  const tab = useUiStore((state) => state.settingsTab);
  const setTab = useUiStore((state) => state.setSettingsTab);
  const visibleTabs = mobile ? tabs.filter(({ value }) => value !== "updates") : tabs;
  const effectiveTab = visibleTabs.some(({ value }) => value === tab)
    ? tab
    : visibleTabs[0].value;
  const showTab = (value: SettingsTab) => setTab(effectiveTab === value ? tab : value);

  return (
    <div className="@container flex h-full min-h-0 flex-col gap-3">
      <h2 className="text-lg font-semibold">Settings</h2>
      <Tabs
        value={effectiveTab}
        onValueChange={(value) => showTab(value as SettingsTab)}
        className="flex min-h-0 flex-1 flex-col"
      >
        <Card className="mb-4">

        <TabsHighlight className="absolute inset-0 rounded-xl bg-muted">
          <TabsList
            variant="line"
            className={`relative grid w-full shrink-0 gap-1 p-2 grid-cols-2 !h-fit ${mobile ? "@min-[500px]:grid-cols-4" : "@min-[500px]:grid-cols-5"}`}
          >
              {visibleTabs.map(({ value, label }) => (
                <TabsHighlightItem key={value} value={value} className="flex-1">
                  <TabsTrigger
                    value={value}
                    className="min-h-11 w-full min-w-0 whitespace-nowrap rounded-xl px-1 py-1 text-left text-xs leading-tight font-medium @min-[500px]:text-center"
                  >
                    {label}
                  </TabsTrigger>
                </TabsHighlightItem>
              ))}
          </TabsList>
        </TabsHighlight>
        </Card>

        <TabsContents className="min-h-0 flex-1">
          <TabsContent value="subscriptions" className="min-h-0 flex-1">
            <SubscriptionList />
          </TabsContent>
          <TabsContent value="serviceProfiles" className="min-h-0 flex-1">
            <ServiceProfileEditor />
          </TabsContent>
          <TabsContent value="routing" className="min-h-0 flex-1">
            <RoutingEditor />
          </TabsContent>
          <TabsContent value="settings" className="min-h-0 flex-1">
            <SettingsForm />
          </TabsContent>
          {!mobile && (
            <TabsContent value="updates" className="min-h-0 flex-1">
              <UpdatePanel />
            </TabsContent>
          )}
        </TabsContents>
      </Tabs>
    </div>
  );
}
