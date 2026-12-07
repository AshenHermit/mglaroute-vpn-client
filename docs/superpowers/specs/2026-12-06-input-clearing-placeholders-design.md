# Input clearing and placeholders

Status: proposed

## Context

A numeric-input fix already lets cleared number drafts stay empty and omit them
from the settings patch; the per-subscription interval draft resets to the
stored value on blank blur. Inventory of all desktop inputs shows every
user-editable text input and textarea already allows full clearing; required
text fields already block Save with a visible error. Missing pieces: most
numeric inputs have no placeholder, and the subscription name placeholder says
`Optional` even though the field is required for Add.

## Decision

Minimal change, no form-state refactor:

- Give every numeric input a placeholder describing its unit/range:
  - `SettingsForm`: test interval (ms), test timeout (ms), test concurrency
    (`1-20`), reconnect cooldown (s), local proxy port.
  - `SubscriptionList`: refetch interval (minutes).
  - `SubscriptionDialog`: feed limit (`1-1000`).
- Change subscription name placeholder from `Optional` to a concrete example.
- Give remaining desktop text inputs placeholders where useful: Ping URL gets a
  sample URL; generated feed URL gets `Generated link appears here`.
- Keep current clearing behaviour:
  - text inputs/textarea drafts are strings and can be emptied;
  - required text fields (`Name`, URL, service profile name/URLs, routing profile
    name, rule remark) block save with existing notice;
  - optional text fields may be saved empty;
  - cleared settings number drafts are omitted from the Save patch;
  - cleared subscription interval blur restores the stored value.
- Add/extend tests asserting cleared drafts/values and placeholders where
  practical.

## Out of scope

No centralized form-state abstraction. No schema/backend changes. No change to
the feed Limit's empty-to-default-200 URL generation.
