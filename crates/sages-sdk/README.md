# sages-sdk

Protocol-agnostic facade over `sages-protocol`, `sages-backends::BackendRegistry`
and `BackendSwitcher`. This is the single session entry point for the Sages app
on the neutral backend path.

- `SagesSdk` owns registered `SdkAccount`s, the registry and at most one active
  `SdkSession`.
- Switching resolves and restores the target before disconnecting the current
  session, so a failed restore leaves the active session intact.
- Every switch bumps a generation that guards `SdkSession::events`, so stale
  backend events never reach the UI.
- `SdkSession` gates capability-specific operations on `Capabilities` and
  downcasts optional traits (`Reactions`, `MediaTransfer`, `Moderation`,
  `Recipients`, `SearchChats`, `Spaces`, `Encryption`, `PresenceApi`, `Threads`),
  returning `ProtocolError::Unsupported` when a backend cannot honor the call.
- `conformance::assert_capability_contract` checks that advertised capabilities
  match implemented traits; backends call it from their test suites.

Matrix remains on its existing `CoreClient` path while the UI migrates
incrementally: account switching -> neutral chat list/timeline -> write actions.
