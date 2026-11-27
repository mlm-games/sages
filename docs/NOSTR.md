# Nostr backend support

The Nostr backend lives in `crates/mages-nostr` and is registered in
`BackendRegistry` as `ProtocolKind::Nostr`. It implements the neutral
`ChatBackend` interface plus every optional capability trait in
`mages-protocol`, so Nostr accounts can use the same chat, thread, reaction,
media, moderation, search, space and presence APIs as Matrix and Chatmail.

Reference for feature parity: 0xchat (`0xchat-app-main`), in particular its
`packages/nostr-dart` and `packages/0xchat-core` packages.

## Feature ledger

| Feature | 0xchat | Mages implementation |
|---|---|---|
| NIP-01 events, filters, metadata, text notes | yes | `nips::profile_event`, `text_note`, `parse_metadata` |
| NIP-02 contact list / follows | yes | `extensions::contact_list`, `parse_contacts` |
| NIP-04 encrypted DM | yes | `dm::nip04_dm`, `dm::decrypt` |
| NIP-05 identifier | yes | `nips::parse_nip05`, `resolve_nip05_url` |
| NIP-09 deletion | yes | `nips::deletion_event`, `ChatBackend::redact` |
| NIP-10 replies / threads | yes | `nips::reply_event`, `Threads` impl |
| NIP-11 relay information | partial in 0xchat | `relays::fetch_relay_information`, `RelayState::supported_nips` |
| NIP-13 PoW | helper only in 0xchat | not exposed (no relay mining requirement in Mages) |
| NIP-17 private DMs | yes | `dm::private_dm`, `dm::decrypt` |
| NIP-18 reposts / quotes | yes | `nips::repost_event`, `nips::quote_event` |
| NIP-19 nsec/npub/note/nprofile/nevent/naddr | yes | `nips::npub`, `nsec`, `note_id`, `bech32_decode` |
| NIP-21 nostr: URIs | yes | `extensions::nostr_uri`, `parse_nostr_uri` |
| NIP-23 longform | decode in 0xchat | `nips::longform_event` (encode + decode) |
| NIP-25 reactions | yes | `nips::reaction_event`, `Reactions` impl |
| NIP-27 mentions | yes | `extensions::parse_mentions` |
| NIP-28 public/private channels | yes | `nips::channel_create`, `channel_message`, `ingest_channel` |
| NIP-29 relay groups | yes | `nips::group_*`, `group_join_event`, moderation |
| NIP-30 custom emoji | yes | `extensions::emoji_tags` |
| NIP-33 coordinates | yes | `nips::EventCoordinate` |
| NIP-40 expiration | yes | `nips::expiration_event`, `is_expired` |
| NIP-42 relay AUTH | yes | `nips::auth_event`, relay state |
| NIP-44 encryption v1/v2 | yes | `dm::nip44_dm`, `dm::decrypt` (SDK-backed) |
| NIP-46 Nostr Connect | yes | `nips::remote_signer_request` |
| NIP-47 NWC | yes | `nips::nwc_request`, `extensions::nwc_request_event` |
| NIP-50 search | yes | `nips::search_filter`, `SearchChats` impl |
| NIP-51 lists (mute/pin/channels/groups/bookmarks) | yes | `nips::simple_list_event`, `categorized_people_event` |
| NIP-55 external signer | Android bridge in 0xchat | desktop has no content-provider signer; NIP-46 covers remote signing |
| NIP-57 zaps | yes | `nips::zap_request`, `extensions::parse_zap_request`, `parse_zap_receipt` |
| NIP-58 badges | yes | `nips::badge_definition`, `badge_award`, `extensions::parse_badge_definition`, `set_profile_badges` |
| NIP-59 gift wrap | yes | `dm::gift_wrap`, `dm::private_dm` |
| NIP-61 nut zaps / Cashu | yes | `extensions::nut_zap_info_event`, `nips::nut_zap_event` (token events); full Cashu mint wallet not ported |
| NIP-65 relay lists | yes | `nips::relay_list_event`, `parse_relay_list`, `relays::apply_relay_list` |
| NIP-78 app data | yes | `nips::app_data_event` |
| NIP-96 file servers | yes | `nips::http_auth_event`, `file_metadata_event_for`, `MediaTransfer` |
| NIP-98 HTTP auth | yes | `extensions::http_auth` |
| NIP-100 call signals | yes | `nips::call_signal`, `extensions::call_event` |
| NIP-101 secret chat | yes | `nips::secret_session_event`, `extensions::secret_chat_event` |
| NIP-104 MLS | event layer only in 0xchat | `extensions::mls_*_event` event layer only (see below) |
| Blossom upload | partial in 0xchat | `extensions::blossom_auth` |
| 0xchat push (kind 22456) | yes | `nips::push_subscription`, `extensions::push_subscription_event` |
| NIP-45 COUNT | not implemented in 0xchat | not implemented (matches reference) |
| NIP-72 moderated communities | not implemented in 0xchat | not implemented (matches reference) |
| NIP-92 imeta | not implemented in 0xchat | `extensions::parse_imeta` (superset) |
| NIP-94 file metadata | partial in 0xchat | `extensions::file_metadata_event` |

## Implementation notes

- `NostrBackend::ingest` decrypts NIP-04/44/17/59 DMs with the account key and
  maps them into neutral chats/messages. Channel events (NIP-28 kinds 40–42)
  become `ChatKind::Channel` conversations.
- Relay categories mirror 0xchat's pool (`general`, `inbox`, `outbox`, `dm`,
  `search`, `group`, `secret`, `signer`, `wallet`, `files`, `temp`).
- The factory accepts nsec or hex secret keys through `Credentials::Token`.
  Password-encrypted ncryptsec (NIP-49) can be decrypted by the `nostr` crate
  but is not wired into the factory yet.
- Typing indicators and delivery receipts are not Nostr protocol features;
  `Capabilities` reports them as false and the trait methods are no-ops.

## Too insane to port

- **Cashu ecash wallet (NUTs 00–11)** and the full npub.cash API: this is a
  separate payment system with mint key derivation, proof storage and network
  APIs. The Nostr-side token events (NIP-61) are implemented, but ecash minting
  and redemption are out of scope for a chat backend.
- **NIP-104 MLS crypto**: 0xchat itself has the Rust crypto package disabled and
  only keeps event plumbing. Mages implements the same event layer; actual MLS
  group encryption would need a full MLS implementation.
- **NIP-55 Android content-provider signers**: platform-specific to Android;
  Mages desktop uses NIP-46 remote signing instead.
- **WebRTC calls (NIP-100 signaling only)**: signaling events are implemented;
  media transport is handled by the separate `mages-call` project, not here.
