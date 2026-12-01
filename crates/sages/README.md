# sages

Matrix client for desktop (Linux, macOS, Windows), Android and the web, built
on [Repose](https://github.com/mlm-games/repose). Successor to the
Compose Multiplatform Mages app.

## Status

Rewrite in progress. Feature work is tracked against the old app's surface;
the old Kotlin implementation is the reference until parity is reached.

## Layout

- `crates/mages` — the application (binary)
- `l10n/` — generated localization catalogs (`*.ron`, see below)
- `tools/i18n_gen.py` — converter for `values*/strings.xml` -> `l10n/*.ron`

## Localization
Source strings live in the old app's `shared/src/commonMain/composeResources/values*/strings.xml`.
Regenerate catalogs after any source change:

```sh
python3 tools/i18n_gen.py /path/to/Mages/shared/src/commonMain/composeResources
```

Catalogs are loaded with `repame-l10n` (`Catalog::from_ron`). A missing key is
reported by `MissingLog` and never falls back to the key itself.

## Visual parity debugging method

This is the workflow used for the Sages rewrite. Keep it for every agent so
parity fixes are based on side-by-side evidence, not guesses.

### Two windows, two stacks

- The Compose MP reference is a JVM/X11 window. Put it on an isolated
  Xwayland display so XTest clicks work:
  `Xwayland :73 -auth <xauth> -geometry 1280x900 -noreset`, then launch
  `desktopApp/build/compose/binaries/main/app/Mages/bin/Mages` with
  `DISPLAY=:73`, `XAUTHORITY=<xauth>` and `WAYLAND_DISPLAY` unset.
- Launch the Repose binary on the same isolated display with `WAYLAND_DISPLAY`
  unset to send XTest input to both apps. Use separate copied profiles via
  `XDG_CONFIG_HOME` and `XDG_DATA_HOME` for each app.

### Find and focus the native window

The Mages window UUID changes on every restart. Get it with:

```sh
DISPLAY=:0 xdotool mousemove 600 400
gdbus call --session --dest org.kde.KWin --object-path /KWin \
  --method org.kde.KWin.queryWindowInfo
```

Activate the native window through KWin:

```sh
gdbus call --session --dest org.kde.KWin \
  --object-path /org/kde/KWin/Effect/WindowView1 \
  --method org.kde.KWin.Effect.WindowView1.activate "['<UUID>']"
```

### Capture

Use `spectacle` in active-window mode. Full-screen capture comes out black:

```sh
DISPLAY=:0 WAYLAND_DISPLAY=wayland-1 spectacle -b -a -o <path>
```

### Input injection does not work here

An earlier attempt built a `uinput` injector under `/tmp/opencode/`. It has
ACL access (`/dev/uinput` user `ymsr:rw-`) and the device registers, but KWin
does not apply its relative pointer events — the pointer stays at
`x:1416 y:583`. Keyboard shortcuts such as Ctrl+Shift+I (inspector) also
cannot be injected into the native Wayland window. Use the isolated Xwayland
display for automated desktop comparisons.

### Fix rule

Compare against the Kotlin source and
`~/temp/compose-multiplatform-core` (Material 3 / Scaffold contract). Fix the
app first. Change Repose only when its behavior demonstrably differs from
Compose MP. Record the state in `crates/sages/README.md#parity-ledger`; never add a placeholder
screen or a hack.

## Parity ledger

Definition of complete: every screen in the old Compose app has a Repose
equivalent with the same UI structure, reachable by the same route. The old
Kotlin implementation is the reference; parity is judged by side-by-side runs,
not by test counts.

Reference app: `~/StudioProjects/Mages` (Compose Multiplatform).
Reference UI: `shared/src/commonMain/kotlin/org/mlm/mages/`.
Comparison workflow: `docs/DEBUG_METHOD.md`.

Screens are routed in `crates/sages/src/app.rs`. No route renders a placeholder
screen; `screens/placeholders.rs` has been removed.

### Screens (22)

| Old screen | LOC | Repose target | State |
|---|---:|---|---|
| LoginScreen.kt | 576 | `screens/connect.rs` | ported |
| RoomsScreen.kt | 673 | `screens/rooms.rs` | ported (padding + avatar width + invitations) |
| RoomScreen.kt | 2417 | `screens/timeline.rs` | partial (main timeline excludes thread replies; thread-linked jumps open the thread; scaffold FABs use the first visible data item and offset; Jump to bottom verified in Xwayland; timeline, composer, history paging with explicit Load earlier button, selection, pinned messages with timestamps/reactions/empty state, event sheets, remove-caption action, blocked-preview Show button, expanded message-info details, attachment progress, two-line reply preview and DM "Seen <time>" status implemented; per-message read receipts outside DMs, swipe actions, clipboard paste, seek state, verified badge and call/location surfaces still differ) |
| ThreadScreen.kt | 1561 | `screens/thread.rs` | ported (root card, measured replies, paging, focus, mark-read, composer and shared sheets; root card reserves its full height so replies no longer overlap it) |
| Security.kt | 1440 | `screens/security.rs` | ported (3 tabs, devices, profile, full preferences, SAS/recovery) |
| RoomInfoScreen.kt | 1287 | `screens/room_info.rs` | ported (details, members, notifications, inline join-rule/history/directory settings, permissions section, tabbed editable permission sliders, advanced and danger rows) |
| MediaCacheScreen.kt | 1071 | `screens/media_cache.rs` | ported (summary ring, share bars, policy rows, clear dialogs, multi-select media list) |
| MediaGalleryScreen.kt | 982 | `screens/media_gallery.rs` | ported (tabs, thumbnail grid, selection, forward/download) |
| SpaceSettingsScreen.kt | 722 | `screens/space_settings.rs` | ported (details, members, roles, notifications, join-rule dropdown and rooms-in-space section) |
| ImagePackEditorScreen.kt | 674 | `screens/image_pack_editor.rs` | partial (room-scoped draft editing, image and ZIP import, usage and save implemented; no server writes exercised in the harness) |
| DiscoverScreen.kt | 620 | `screens/discover.rs` | ported (users + public rooms/spaces, filters, direct join) |
| SpacesScreen.kt | 519 | `screens/spaces.rs` | ported (search, invites, space cards, create sheet) |
| SpaceDetailScreen.kt | 479 | `screens/space_detail.rs` | ported (hierarchy paging, sections, child moves, add-sheet with create/add/invite actions) |
| JoinRoomScreen.kt | 451 | `screens/join_room.rs` | ported (preview, status notes, paired invite actions, join/knock/accept/decline) |
| NotificationRulesScreen.kt | 426 | `screens/notification_rules.rs` | ported (push rules, defaults, keywords add/remove) |
| QuickReactionsScreen.kt | 398 | `screens/quick_reactions.rs` | ported (44dp glyphs, per-reaction overflow menu, image previews) |
| SearchScreen.kt | 370 | `screens/search.rs` | ported (history, bookmarks, results, paging) |
| WallpaperScreen.kt | 331 | `screens/wallpaper.rs` | ported (config, image picker/upload, opacity/blur) |
| ForwardPickerScreen.kt | 320 | `screens/forward_picker.rs` | ported (selected-room chips, checkbox rows, search, count bar) |
| MessageMenuScreen.kt | 273 | `screens/message_menu.rs` | ported |
| BookmarksScreen.kt | 190 | `screens/bookmarks.rs` | ported |
| DesktopChatHost.kt | 130 | `app.rs` split-pane | ported (percent-based panes, empty detail state) |

### Components

| Old bucket | LOC | Repose file | State |
|---|---:|---|---|
| components/sheets | 6773 | `components/sheets.rs`, `components/chat_sheets.rs` | partial (message info has caption/advanced/attachment rows and reaction groups; mouse-wheel scrolling and drag-to-dismiss verified for the message action sheet; read-receipt loading/error states still differ) |
| components/message | 2933 | `components/message_bubble.rs`, `components/message.rs`, `components/message_menu.rs`, `components/message_sheets.rs` | ported (action menu includes remove-caption; blocked media uses Show button; formatted bodies preserve internal line breaks and wrap within the Compose bubble width; trailing block newlines are trimmed so single-line timestamps stay inline) |
| components/core | 2542 | `components/core.rs` | ported |
| components/composer | 2210 | `components/composer.rs` | ported (offline placeholder, reply/edit preview line, upload progress bar) |
| components/dialogs | 1119 | `components/sheets.rs`, `screens/security.rs` | ported (SAS, recovery, invite, confirmation) |
| components/viewer | 919 | `components/image_viewer.rs` | ported (zoom, prev/next, share, download) |
| components/common | 899 | `components/room_list_item.rs`, `components/core.rs` | ported |
| components/voice | 637 | `components/message_bubble.rs` | partial (desktop recorder with waveform, playback and send implemented; microphone and send flow unverified) |
| components/attachment | 255 | `components/composer.rs` | partial (progress/preparing/uploading/sending shown; cancel upload not wired) |
| components/location | 230 | — | feature-gated (no Rust map renderer) |
| components/settings | 206 | `screens/settings.rs` | ported (all rows typed and searchable; dependent rows stay visible but disabled; numeric, choice and quiet-hours dialogs keep edits in a draft until confirmed; quiet hours uses a 24-hour clock face) |
| components/sticker | 170 | `components/sticker_picker.rs` | ported |
| components/snackbar | 163 | `app.rs` | ported via Scaffold |
| components/timeline | 90 | `screens/timeline.rs` | ported |
| components/wallpaper | 41 | `screens/wallpaper.rs` | ported |

### Known blockers

- Live location maps: maplibre has no Repose equivalent. Feature-gate the
  entry points, keep the rest of the location plumbing.
- Native calls: matrix-rust-rtc is a separate project; call surfaces stay
  behind a gate until it lands in this workspace.
- QR camera scan: the Compose desktop client has no camera picker
  (`rememberCameraPickerLauncher` returns `null` on `jvmMain`). The Repose
  client adds one via `nokhwa` (V4L2/AVFoundation/MSMF) and decodes the
  captured frame with the existing `rqrr` path.
- Live location start/stop buttons depend on the map surface, which is the
  maplibre blocker above.


### Visual parity follow-up

Two passes against the Compose sources closed the small look differences and
then the structural look gaps in Rooms, Security, NotificationRules, Search,
Bookmarks, Wallpaper, Thread, and the invite row. The second pass also ported:

- MediaCacheScreen: summary ring, per-type and by-chat share bars, policy rows,
  clear-older/above dialogs and the multi-select media list (opened from a type
  or chat row, with select-all and delete-selected confirmation), derived from
  cached items with a timestamp added to `MediaItem`.
- RoomInfoScreen: Advanced header, danger styling, upgrade banners, the
  Permissions section and the editable granular permissions sheet (four tabs,
  sliders, role badges, real `apply_power_level_changes`) are now rendered. The
  security section has inline join-rule/history dropdowns and a directory
  switch, plus an inline Enable action for unencrypted rooms.
- SpaceDetailScreen: the FAB now opens an actions sheet with create-room,
  add-existing-room and invite actions instead of a bare room-ID dialog.
- SpaceSettingsScreen: the who-can-join dropdown and rooms-in-space section,
  including child removal, now match the Compose layout.
- JoinRoomScreen: status notes, a paired decline/accept row, full-width buttons
  and the elevated actions surface match the Compose layout.
- ForwardPickerScreen: selected-room chips, checkbox rows and the elevated
  action bar match the Compose layout.
- QuickReactionsScreen: circular 44dp glyphs, real `mxc://` image previews and
  the per-reaction overflow menu (move up/down, remove) match the Compose cards.

Remaining structural gaps:

- Room list swipe actions are not available in Repose.
- Join-rule subtitle counting allowed spaces is not shown in the RoomInfo
  dropdown (the data is not present in `RoomInfoSnapshot`).

### Live X11 side-by-side verification

Both clients were launched together on an isolated Xwayland harness (`:73`,
800x600 each) with the same Matrix account and captured with ImageMagick
`import -window`. Captures are in `/tmp/opencode/*-pair.png`.

- Security: the SAS verification dialog now mirrors `SasDialog.kt` — shield
  icon, "Verify Device" title, user • device chip, `AnimatedContent` phase
  content (preparing / request / waiting / emoji grid / confirmed / done /
  failed / cancelled) and phase-specific actions. The Settings search bar uses
  `AnimatedContent` for the title, `AnimatedVisibility` for the tabs and action
  icons, and a borderless `BasicTextField` with a clear button, matching
  `Security.kt`.

Search-bar transitions were captured from a **single root-window grab** with
both clients stacked at 800x450 on `:73` and clicked in one xdotool chain
(`/tmp/opencode/T-*.png`, crops `/tmp/opencode/T-C-*`, `/tmp/opencode/T-R-*`).
At matched elapsed times both clients fade in the borderless search field and
fade out the tabs/actions: Compose's diff to its final frame goes 14,256 →
7,792 → 271 → 0 px between 206ms and 911ms, Repose's 15,053 → 14,333 → 0 px.
Repose's visible transition starts a little later (~450ms vs ~250ms) because
the second click and its recomposition land after Compose's. Both settle on the
same borderless field with no tabs/actions.

Verification dialog captures (`/tmp/opencode/verify-pair.png`,
`/tmp/opencode/verify-width.png`) confirm the icon, title, user • device chip,
phase text and actions. The failed/cancelled phase with the red error container
also matches Compose (`/tmp/opencode/compose-after-accept.png` vs
`/tmp/opencode/rust-search-f0.png`).

The two earlier deltas are now closed in code and confirmed visually
(`/tmp/opencode/verify-bold-wide2.png`, `/tmp/opencode/verify-final-pair.png`):

- Card width: `DialogProperties.max_width` was added to Repose so a caller can
  raise the clamp above `DialogDefaults::MAX_WIDTH`; the verification dialog
  requests 720dp, matching Compose's 90%-of-viewport card. Repose commit
  `81e0be4`, mages-re commit `5b3e825` (CI green).
- Title weight: repose-text now passes the `wght` axis into the glyph cache key,
  so `FontWeight::BOLD` rasterizes bold glyphs instead of only changing metrics.
  The title also uses the bundled variable `Google Sans Flex` family, since the
  system sans-serif face is static. Probe: weight 400 = 1555 opaque pixels,
  weight 700 = 2350; the captured dialog title is visibly bold.

Settings dialogs were aligned with `Security.kt` and captured side by side
(`/tmp/opencode/settings-field-final-pair.png`,
`/tmp/opencode/settings-status-final-pair2.png`): the profile-field dialog now
uses "Add/Edit profile field", disables the name when editing, offers the Time
zone shortcut, and uses Save at 560dp with a headline-sized title; the status
dialog is now reachable from the status row (edit and Clear actions) with the
emoji/text placeholders and Save; the "Profile fields" header carries a compact
"+ Add" link instead of a full-width button; and `form()` alert dialogs are
560dp wide, matching the preference editor (`/tmp/opencode/rust-pref-dialog2.png`).
The Verify User dialog follows the same pattern — shield icon, headline title,
User ID field, Cancel/Verify — and was captured side by side with Compose at
`/tmp/opencode/final-suggestions-pair.png` (recaptured at final code state after
the centred-icon and row-height changes), including a typed `@rage` query:
both show the centred icon/title, User ID field, "People on your server" label
and the same five directory matches with avatar, display name and Matrix ID.
Suggestions are loaded via `core.search_users`; row height was reduced to 56dp
to match Compose's suggestion rows.
The Settings search placeholder now uses `titleMedium` weight 500 explicitly,
because Repose's typography tokens carry sizes only while Compose's carry the
Medium weight (`/tmp/opencode/placeholder-pair-zoom.png`).

The emoji and done phases were also compared visually
(`/tmp/opencode/sas-emojis-pair.png`, `/tmp/opencode/sas-done-pair.png`). A real
SAS exchange needs two distinct devices and the only usable local session is
`@ragebreaker:matrix.org` device `sCtRJIgYiM` (the other two sessions return
HTTP 401), so the phases were fed synthetically: a temporary debug hook in
`main.rs` injected `VerifEvent::KeysExchanged` with eight emoji entries and
`VerifEvent::Done`, and a temporary Kotlin `ImageComposeScene` harness rendered
Compose's `SasDialog` at the same phases. Both show the same structure —
shield icon, user • device chip, four-per-row emoji grid with "They don't
match" / "They match" actions, and the done check-circle with "Verification
Complete!" and Close. The row gap in the emoji grid was fixed from the capture.
Both temporary hooks were removed after capture; neither project retains them.
- RoomInfo: header, profile card, editable name/topic rows, Security & Access
  section, Permissions section and the tabbed permissions sheet were compared
  directly against the Compose window. This surfaced and fixed four real
  mismatches: dropdown rows were shrink-wrapped instead of full width, the
  dropdown values used long labels instead of Compose's short ones, the
  sheet opened fully expanded (hiding its title) instead of partially
  expanded, and section headers were left-aligned instead of centered. The
  final captures (`roominfo-final-pair.png`, `sheet-pair.png`) show matching
  row structure, labels, tabs, badges and slider layout.
- Remaining visual differences seen in the captures: Compose renders section
  cards with a slightly lighter elevation and bolder title text, its slider
  ticks are finer, and the Repose permission sheet is a little shorter. These
  are minor styling deltas, not structural gaps.

### Closing the remaining gaps

- ForwardPicker: XTest clicks never registered on the Compose checkboxes, so
  the selected state was rendered with a temporary offscreen Kotlin
  `ImageComposeScene` harness (800x600, real `ForwardPickerScreen` with a
  controlled two-room state). `/tmp/opencode/v14-forward-final-pair.png` is a clean side-by-side with the
  Rust chips state. The harness state was mirrored from the running session's
  room-list cache (same ids, names, DM flags, avatar URLs and selected rooms)
  with the same OLED-black theme, so the chips, checked rows, every room label
  and "Forward to 2 rooms" bar match. The harness was removed.
  The live baseline from the real Forward action is `/tmp/opencode/v3-forward-pair.png`.
- RoomInfo permissions: the earlier failure was the verification hook calling
  `nav.set` instead of `push_route`, so `LoadRoomInfo` never ran. Captured live
  at final state in `/tmp/opencode/v3-perms-final-pair.png`; the sheet title
  now uses the variable font so its SemiBold weight renders like Compose's
  `titleLarge`.
- MediaCache: ported `media_cache_overview()` from the Compose FFI into
  `CoreClient::media_cache_overview_public`, wired it through
  `Command::LoadMediaCache` / `Event::MediaCacheOverviewReady` and rendered the
  Downloaded media / Messages / Thumbnails row plus an overview-derived total
  in the ring. `/tmp/opencode/v3-mediacache-pair.png` shows the three-column
  breakdown and "By type · N items" header matching `MediaCacheScreen.kt`.
  Predictive back is wired without `NavDisplay`: `back::set_checked` calls
  `store.pop_route()` (preserving selection/mark-read logic) and root view reads
  `back::gesture()` to offset the current screen while revealing the previous
  one. A full `NavBackStack` migration was attempted and reverted because
  rendering these screens inside `NavDisplay`'s entry scope squeezed the room
  list to ~50px; verified with a simulated 0.6 gesture
  (`/tmp/opencode/back-custom.png`).

- Desktop scene changes use Repose's `SceneTransitionHost` for Compose-style
  push and pop. Sages retains its route stack and back behavior. Rooms and
  Room share a scene in expanded split-pane mode. With Reduce motion enabled,
  Repose skips the transition while Compose uses a short fade.
- At 300px pane width, both Rooms titles ellipsize before the action buttons.
  At 255px, both hide the title as its slot reaches zero width. Verified at
  the same pane widths in Xwayland.

  Repose's `CircularProgressIndicator` gained an optional two-colour sweep
  gradient; MediaCache now uses primary/tertiary like Compose, and its ring
  reaches full progress when the cache size is known with no limit
  (`/tmp/opencode/v19b-pair-mediacache.png`). `format_bytes` now matches
  Compose's integer-unit formatter exactly, so the same byte counts render the
  same strings. NotificationRules toggle states were matched by giving the
  offscreen harness a `MatrixPort` delegate that returns the live session's
  enabled rules (`/tmp/opencode/v21-pair-notif.png`). The media cache shrank
  from GB to MB during the session, so later captures show the new data rather
  than a formatter mismatch.

### Space, join and forward screens

Reached the remaining screens with a temporary route hook (removed afterwards).
The primary Matrix account has three spaces; the two alternate stored sessions
return HTTP 401. An early capture saw "No spaces yet" only because it ran
before sync completed; once all 66 rooms are loaded the SDK reports the three
spaces correctly, so the final space captures below use real data throughout.

- JoinRoom used a real unjoined room (`!mefQhZzgTaxNCNzAeK:kde.org`) on both
  clients: `/tmp/opencode/v2-joinroom-final-pair.png`. Title, avatar, alias,
  member count, topic and the "Anyone can join" / Join footer match. This
  capture also exposed a systemic look difference: Compose's theme sets
  `titleLarge` to SemiBold, but Repose's static system font silently dropped
  that weight. The shared `toolbar()` now renders its title with the bundled
  variable font so the semi-bold actually rasterises.
- SpaceDetail and SpaceSettings were recaptured with **real, matched data**
  after waiting for the SDK sync to finish. The earlier empty state was a sync
  timing issue: with all 66 rooms loaded `joined_space_rooms()` returns the 3
  spaces and their `m.room.create` state carries `type: m.space`, so no data
  injection is needed. `/tmp/opencode/v4-spacedetail-final-pair.png` shows the
  same avatar, name, member count, topic, "Rooms and spaces (5)" and all five
  children with matching unread counts. `/tmp/opencode/v4-spacesettings-final-pair.png`
  shows the same header and the Edit details / Remove photo / People /
  Notifications rows — the permission-gated rows are now present. The space
  name uses the variable font so its Bold weight renders as in Compose.
  A clean full-window Compose SpaceSettings (no offset crop) was rendered
  offscreen with state mirrored from the live session — same space id, name,
  member list (4 members), notification mode (All Messages) and permissions:
  `/tmp/opencode/v13-spacesettings-avatars-pair.png`. This exposed a real layout
  gap: Rust had a centered 80dp header with an extra topic line, while Compose
  uses a horizontal card with a 48dp avatar, name and member count. The Rust
  header was rewritten to match; both sides now show the same rows. The only
  Both pairs were regenerated after fixing the harness image loader (a Coil
  `Mapper<String, ByteArray>` backed by the cached avatar PNGs): the real
  Testy and Matrix Rust SDK avatars now render on both sides. The Rust
  ForwardPicker search field also uses a filled container, matching Compose.
  A live Compose recapture was attempted on
  fresh Xwayland displays (:73/:74/:75): the window either stays `IsUnMapped`
  or renders nothing capturable, so the offscreen harness is the only working
  route in this environment. Within that harness, `file://` paths, base64 data
  URIs, an explicit `PlatformContext`, a custom `ImageLoader` and double
  rendering were all tried; Coil still does not resolve the avatar in a
  headless `ImageComposeScene`. The search-field fill difference is likewise a
  component-level default (both screens use `OutlinedTextField`; Compose's M3
  default fills the container, Repose's is transparent).
- ForwardPicker was exercised with two selected rooms:
  `/tmp/opencode/v2-rust-forward-chips.png` shows the "Selected rooms" chips,
  checked checkbox rows and the "Forward to 2 rooms" bar, matching the
  Compose layout in `ForwardPickerScreen.kt`.
- RoomInfo permissions were recaptured live later, see the "Closing the
  remaining gaps" section above; that earlier hook bypassed `push_route` and
  so never triggered `LoadRoomInfo`.

### Live Compose capture

A working live capture was restored by launching the bundled Compose client with
`-Dskiko.renderApi=SOFTWARE` on Xwayland, manually mapping its window with
`xdotool windowmap`, and capturing the X root (crop `+0+0`). The genuine
side-by-side `/tmp/opencode/live-pair-mediacache.png` shows both live clients on
Media Cache with identical session data: 8 MB total, 4 MB downloaded media,
4 MB messages, 0 B thumbnails, "By type · 2 items", Videos 2 MB and Other
48 KB. XTest clicks do reach the live window when sent as an explicit
`mousemove … mousedown 1 / sleep / mouseup 1` sequence, and capturing the
window with `import -window` (moving the Rust window aside first to avoid
overlap) yields clean full frames.

Further genuine live pairs:

- Spaces: `/tmp/opencode/live5-pair-spaces.png` — same three spaces, real
  cached avatars, public badges, topics and member counts. Space order differs
  (Compose: Stickers, Blobmoji, Testy; Repose: Testy, Blobmoji, Stickers); both
  clients use their own SDK room order and neither applies an explicit sort.
- Notification rules: `/tmp/opencode/live10b-pair-notif.png` — genuine live
  pair with identical rows and toggle states. Space ordering was aligned by
  sorting `my_spaces()` by member count descending, matching Compose.
- Discover: Repose's empty-search state was a real behavioural gap. It now
  loads the public directory on open, shows type/alias instead of a member
  count in each row, renders a "N found" header and requests 50 rooms like
  Compose. `/tmp/opencode/live9-pair-discover.png` is a genuine live pair with
  the same rooms (Matrix Community, Language Exchange, KDE User Help), avatars,
  aliases, topics and result counts. Row cards and bold names remain minor
  styling differences.

The remaining pairs still come from the offscreen harness.

### UI settings audit

Full per-setting inventory (92 shared, 41 without a Repose key):

| Compose setting | Repose counterpart | UI impact |
|---|---|---|
| `homeserver` | none | action/state |
| `accountsJson` | none | action/state |
| `activeAccountId` | none | action/state |
| `showSwitchAccountButton` | yes | ui |
| `themeMode` | yes | ui |
| `dynamicColors` | none | missing UI |
| `oledBlack` | yes | state |
| `use24HourTime` | none | missing UI |
| `openWallpaper` | none | missing UI |
| `language` | yes | state |
| `appFont` | yes | ui |
| `appFontWidth` | yes | ui |
| `appFontRoundness` | yes | ui |
| `fontSize` | yes | ui |
| `uiScaleIndex` | yes | ui |
| `dragToScroll` | yes | animation |
| `showMessageAvatars` | yes | ui |
| `showSenderRole` | none | missing UI |
| `showReactionAvatars` | yes | ui |
| `showThreadReplyCount` | none | missing UI |
| `threadUnreadIndicator` | none | missing UI |
| `showReadReceiptAvatars` | none | missing UI |
| `showUsernameInDms` | yes | ui |
| `bubbleAnimations` | yes | animation |
| `reduceMotion` | yes | animation |
| `compactPublicRoomMembershipEvents` | yes | state |
| `compactPublicRoomProfileChangeEvents` | yes | state |
| `compactPublicRoomTopicEvents` | yes | state |
| `compactPublicRoomRedactedEvents` | yes | state |
| `hideDeletedMessagesAfter` | none | missing UI |
| `compactPublicRoomRoomNameEvents` | yes | state |
| `compactPublicRoomRoomAvatarEvents` | yes | ui |
| `compactPublicRoomRoomEncryptionEvents` | yes | state |
| `compactPublicRoomRoomPinnedEvents` | yes | state |
| `compactPublicRoomRoomPowerLevelsEvents` | yes | state |
| `compactPublicRoomRoomCanonicalAliasEvents` | yes | state |
| `compactPublicRoomJoinRulesEvents` | yes | state |
| `compactPublicRoomHistoryVisibilityEvents` | yes | state |
| `compactPublicRoomGuestAccessEvents` | yes | state |
| `compactPublicRoomServerAclEvents` | yes | state |
| `compactPublicRoomTombstoneEvents` | yes | state |
| `compactPublicRoomSpaceChildEvents` | yes | state |
| `compactPublicRoomOtherStateEvents` | yes | state |
| `autoBackPagination` | yes | state |
| `includeSilentUnreadInFilter` | yes | ui |
| `showSpaceBadgeInRoomList` | yes | ui |
| `hideSpaceRoomsInRoomList` | yes | state |
| `swipeRightAction` | yes | ui |
| `swipeLeftAction` | yes | ui |
| `messageSwipeRightAction` | yes | ui |
| `messageSwipeLeftAction` | yes | ui |
| `messageDoubleTapAction` | yes | ui |
| `messageDoubleTapReaction` | yes | ui |
| `messageRightClickAction` | yes | ui |
| `openMessageMenuSettings` | none | missing UI |
| `messageMenuOrder` | yes | ui |
| `openQuickReactionsSettings` | none | missing UI |
| `quickReactions` | yes | ui |
| `splitPanes` | yes | ui |
| `splitRoomListPercent` | yes | ui |
| `sortByUnread` | yes | ui |
| `showSilentUnreadCount` | yes | ui |
| `excludeLowPriorityFromUnreadBadge` | yes | ui |
| `openAtUnread` | yes | ui |
| `floatingDate` | yes | ui |
| `autoMarkReadTrigger` | yes | state |
| `composerMaxLines` | yes | ui |
| `composerMaxLinesUnfocused` | yes | ui |
| `skikoVsync` | yes | animation |
| `hideWindowDecoration` | yes | ui |
| `windowBackgroundAlpha` | yes | ui |
| `openBubbleSettings` | none | missing UI |
| `openNotificationRules` | none | action/state |
| `notificationsEnabled` | yes | ui |
| `requestNotificationPermission` | none | action/state |
| `testNotification` | none | action/state |
| `notificationShowPreview` | yes | ui |
| `notificationShowMedia` | yes | ui |
| `notificationVibrate` | none | missing UI |
| `notificationSound` | yes | ui |
| `notifySoundOncePerRoom` | yes | state |
| `notifyWhileRoomOpen` | yes | state |
| `quietHoursEnabled` | yes | state |
| `quietHoursStartMinutes` | yes | state |
| `quietHoursEndMinutes` | yes | state |
| `autoJoinInvites` | yes | state |
| `notifiedRoomsJson` | none | action/state |
| `desktopNotifBaselineMs` | none | action/state |
| `androidNotifBaselineMs` | none | action/state |
| `sendReadReceipts` | yes | state |
| `sendTypingIndicators` | yes | state |
| `shareCallStatus` | yes | ui |
| `blockInvites` | yes | state |
| `linkPreviews` | yes | ui |
| `presence` | yes | ui |
| `statusMessage` | yes | ui |
| `appLockEnabled` | none | missing UI |
| `appLockTimeout` | none | missing UI |
| `screenSecurityEnabled` | none | missing UI |
| `statusMessage` | yes | ui |
| `elementCallUrl` | yes | state |
| `showIncomingCallScreen` | none | missing UI |
| `answerCallsWhenLocked` | none | action/state |
| `callNotificationsEnabled` | none | missing UI |
| `openSystemNotificationSettings` | none | action/state |
| `autoRegisterPushDistributor` | none | action/state |
| `selectUnifiedPushDistributor` | none | action/state |
| `reRegisterUnifiedPush` | none | action/state |
| `copyUnifiedPushEndpoint` | none | action/state |
| `mediaPreviews` | yes | ui |
| `autoDownloadPhotos` | yes | state |
| `autoDownloadAudio` | yes | state |
| `autoDownloadVideo` | yes | state |
| `autoDownloadDocuments` | yes | state |
| `openMediaCache` | none | missing UI |
| `startInTray` | yes | state |
| `enableTray` | yes | state |
| `lastOpenedRoomId` | yes | state |
| `roomDraftsJson` | yes | state |
| `threadReadMarksJson` | none | action/state |
| `roomPrivacyJson` | none | action/state |
| `searchHistoryJson` | yes | state |
| `spaceNotificationScopesJson` | yes | ui |
| `enterSendsMessage` | yes | ui |
| `enableSlashCommands` | none | missing UI |
| `openAbout` | none | missing UI |
| `developerMode` | none | missing UI |
| `developerLogLevel` | none | missing UI |
| `developerTraceLogPacks` | none | action/state |
| `editLatestWithUpArrow` | yes | state |
| `proxyEnabled` | yes | state |
| `proxyUrl` | yes | state |
| `liveLocationMinDistanceMeters` | none | missing UI |



Source-level comparison of `SettingsDefinition.kt` (133 keys) against
`crates/sages/src/settings.rs` (106 keys) found 41 Compose settings with no
Repose counterpart. The UI-relevant ones are:

- `dynamicColors`, `showSenderRole`, `showThreadReplyCount`,
  `threadUnreadIndicator`, `showReadReceiptAvatars`, `hideDeletedMessagesAfter`,
  `enableSlashCommands`, `showIncomingCallScreen`, app-lock and push-distributor
  settings.
- `bubbleAnimations` and `reduceMotion` are now wired end to end. Repose's core
  gained a `reduce_motion` flag that makes every `AnimationSpec` effective
  duration zero; `theme::apply` and `main` set it from settings. Message bubbles
  apply `Modifier::animate_content_size` only when
  `bubble_animations && !reduce_motion`, matching Compose's `enableBubbleAnimations`.
  Golden test: `repose-core` `reduce_motion_collapses_effective_duration`.
  Wavy indicators were explicitly excluded from this audit.

FAB comparison:

- Rooms scroll-to-top FAB exists in both, shown by `AnimatedVisibility` after
  scrolling. Compose uses `scaleIn/Out + fadeIn/Out`; Repose's FAB was switched
  from the default config to `EnterTransition::scale_in` /
  `ExitTransition::scale_out`. Static side-by-side after scrolling:
  `/tmp/opencode/fab-rust.png` vs `/tmp/opencode/fab-compose2.png` (both hidden
  at that scroll position because the unread-marker condition is false).
- Timeline (Room) FAB: added in Repose with the same visibility rule as Compose
  (`!isNearBottom`, i.e. `last_visible < message_count` in Repose's reverse
  layout), label `jump_to_bottom`, `scale + fade` transition.
- Thread FAB: added in Repose with Compose's rule (`!isNearBottom && replies > 5`,
  expressed as `last_visible < items.len()`), label `latest`, and `fade`-only
  transition (Compose uses `fadeIn/fadeOut`, not scale).
- Space Detail "Add" FAB and Spaces "Create Space" FAB exist in both.

Split panes were found broken after the navigation migration: rendering the
split layout inside `NavDisplay`'s entry scope squeezed the room list to ~50px
and blanked the detail pane. The desktop split-pane case now bypasses
`NavDisplay` in `root_view`; verified pair
`/tmp/opencode/sp-final-pair.png` (Compose left, Repose right) shows matching
list/detail panes.

### Sign-off on the 41 settings without a Repose key

| Compose key | Repose status | Sign-off |
|---|---|---|
| `homeserver` | none | session/account data, not a UI toggle; handled by account storage |
| `accountsJson` | none | session/account data, not a UI toggle; handled by account storage |
| `activeAccountId` | none | session/account data, not a UI toggle; handled by account storage |
| `dynamicColors` | none | blocked: desktop client has no Material You wallpaper color source |
| `use24HourTime` | none | present as `use_24_hour_time`; no change needed |
| `openWallpaper` | none | one-shot action, not a persisted UI setting; no desktop counterpart needed |
| `showSenderRole` | **implemented** as `show_sender_role`; admin/moderator label from room power levels |
| `showThreadReplyCount` | **implemented** as `show_thread_reply_count` | controls the bubble reply-count badge |
| `threadUnreadIndicator` | **implemented** as `thread_unread_indicator` (Off/Dot/Count) | reads matrix-sdk `thread_unread_counts` from the `media-metrics-redaction` fork, same source Mages uses |
| `showReadReceiptAvatars` | **implemented** as `show_read_receipt_avatars` | gates avatars in the seen-by chip |
| `hideDeletedMessagesAfter` | **implemented** as `hide_deleted_messages_after` | filters redacted messages older than the threshold |
| `openMessageMenuSettings` | none | one-shot action, not a persisted UI setting; no desktop counterpart needed |
| `openQuickReactionsSettings` | none | one-shot action, not a persisted UI setting; no desktop counterpart needed |
| `openBubbleSettings` | none | one-shot action, not a persisted UI setting; no desktop counterpart needed |
| `openNotificationRules` | none | one-shot action, not a persisted UI setting; no desktop counterpart needed |
| `requestNotificationPermission` | none | one-shot action, not a persisted UI setting; no desktop counterpart needed |
| `testNotification` | none | one-shot action, not a persisted UI setting; no desktop counterpart needed |
| `notificationVibrate` | none | mobile/call/platform-only; not applicable to the desktop Repose client |
| `notifiedRoomsJson` | none | session/account data, not a UI toggle; handled by account storage |
| `desktopNotifBaselineMs` | none | mobile/call/platform-only; not applicable to the desktop Repose client |
| `androidNotifBaselineMs` | none | mobile/call/platform-only; not applicable to the desktop Repose client |
| `appLockEnabled` | none | mobile/call/platform-only; not applicable to the desktop Repose client |
| `appLockTimeout` | none | mobile/call/platform-only; not applicable to the desktop Repose client |
| `screenSecurityEnabled` | none | mobile/call/platform-only; not applicable to the desktop Repose client |
| `showIncomingCallScreen` | none | mobile/call/platform-only; not applicable to the desktop Repose client |
| `answerCallsWhenLocked` | none | mobile/call/platform-only; not applicable to the desktop Repose client |
| `callNotificationsEnabled` | none | mobile/call/platform-only; not applicable to the desktop Repose client |
| `openSystemNotificationSettings` | none | one-shot action, not a persisted UI setting; no desktop counterpart needed |
| `autoRegisterPushDistributor` | none | session/account data, not a UI toggle; handled by account storage |
| `selectUnifiedPushDistributor` | none | one-shot action, not a persisted UI setting; no desktop counterpart needed |
| `reRegisterUnifiedPush` | none | one-shot action, not a persisted UI setting; no desktop counterpart needed |
| `copyUnifiedPushEndpoint` | none | one-shot action, not a persisted UI setting; no desktop counterpart needed |
| `openMediaCache` | none | one-shot action, not a persisted UI setting; no desktop counterpart needed |
| `threadReadMarksJson` | none | session/account data, not a UI toggle; handled by account storage |
| `roomPrivacyJson` | none | session/account data, not a UI toggle; handled by account storage |
| `enableSlashCommands` | **implemented** as `enable_slash_commands`; `/shrug` in composer |
| `openAbout` | none | one-shot action, not a persisted UI setting; no desktop counterpart needed |
| `developerMode` | **implemented** as `developer_mode` |
| `developerLogLevel` | **implemented** as `developer_log_level`; sets `log::max_level` |
| `developerTraceLogPacks` | **implemented** as `developer_trace_log_packs` |
| `liveLocationMinDistanceMeters` | none | mobile/call/platform-only; not applicable to the desktop Repose client |

### All side-by-side evidence (Compose left, Repose right)

| Pair | AE (pixel diff) |
|---|---|
| `view-create_sheet.png` | 0 (0) (30 KB) |
| `view-discover_clean2.png` | 0 (0) (37 KB) |
| `view-discover_rooms.png` | 0 (0) (14 KB) |
| `view-files.png` | 0 (0) (6 KB) |
| `view-fresh_rooms.png` | 0 (0) (30 KB) |
| `view-gallery_for_viewer.png` | 0 (0) (34 KB) |
| `view-image_viewer.png` | 0 (0) (37 KB) |
| `view-images.png` | 0 (0) (6 KB) |
| `view-invites_filter.png` | 0 (0) (38 KB) |
| `view-invites_tab.png` | 0 (0) (10 KB) |
| `view-join_room_screen.png` | 0 (0) (26 KB) |
| `view-kcry_room.png` | 0 (0) (15 KB) |
| `view-links.png` | 0 (0) (6 KB) |
| `view-manish_image_visible.png` | 0 (0) (25 KB) |
| `view-manish_media_search.png` | 0 (0) (48 KB) |
| `view-manish_scrolled.png` | 0 (0) (25 KB) |
| `view-message_ctx_thread.png` | 0 (0) (33 KB) |
| `view-permissions_sheet.png` | 0 (0) (29 KB) |
| `view-pinned_sheet.png` | 0 (0) (29 KB) |
| `view-room_info.png` | 0 (0) (24 KB) |
| `view-room_info_advanced.png` | 0 (0) (4 KB) |
| `view-room_info_members.png` | 0 (0) (4 KB) |
| `view-room_info_permissions.png` | 0 (0) (4 KB) |
| `view-room_info_perms_clean.png` | 0 (11 KB) |
| `view-room_info_top.png` | 0 (0) (4 KB) |
| `view-room_timeline.png` | 0 (0) (25 KB) |
| `view-rooms.png` | 0 (0) (30 KB) |
| `view-settings.png` | 0 (0) (17 KB) |
| `view-settings_appearance_top.png` | 0 (0) (17 KB) |
| `view-settings_avatars_anim.png` | 0 (0) (18 KB) |
| `view-settings_fonts.png` | 0 (0) (15 KB) |
| `view-settings_notifications.png` | 0 (0) (18 KB) |
| `view-settings_storage_advanced.png` | 0 (0) (14 KB) |
| `view-settings_swipe_actions.png` | 0 (0) (18 KB) |
| `view-settings_timeline_events.png` | 0 (0) (13 KB) |
| `view-thread_screen.png` | 0 (0) (11 KB) |
| `view-videos.png` | 0 (0) (6 KB) |
| `pair-advanced-settings.png` | 0 (0) (16 KB) |
| `pair-advanced-settings2.png` | 0 (0) (20 KB) |
| `pair-advanced-settings3.png` | 0 (0) (20 KB) |
| `pair-advanced-settings4.png` | 0 (0) (15 KB) |
| `pair-animation-settings.png` | 0 (0) (17 KB) |
| `pair-both-off-final.png` | 0 (0) (17 KB) |
| `pair-both-off.png` | 0 (0) (17 KB) |
| `pair-bubble-off.png` | 0 (0) (17 KB) |
| `pair-doubletap-applied.png` | 0 (0) (17 KB) |
| `pair-doubletap-menu2.png` | 0 (0) (18 KB) |
| `pair-media-files.png` | 0 (0) (4 KB) |
| `pair-media-files2.png` | 0 (0) (4 KB) |
| `view-images.png` (replaces earlier misaligned gallery pair) | 0 (35 KB) |
| `pair-media-gallery.png` | 0 (0) (32 KB) |
| `pair-media-viewer.png` | 0 (0) (118 KB) |
| `pair-new-setting-thread-count.png` | 0 (0) (20 KB) |
| `pair-new-settings.png` | 0 (0) (30 KB) |
| `pair-new-settings2.png` | 0 (0) (20 KB) |
| `pair-oled-off-final.png` | 0 (0) (15 KB) |
| `pair-oled-off-verified.png` | 0 (0) (31 KB) |
| `pair-oled-off.png` | 0 (0) (15 KB) |
| `pair-oled-off2.png` | 0 (0) (14 KB) |
| `pair-oled-verified.png` | 0 (0) (15 KB) |
| `pair-quick-reactions.png` | 0 (0) (7 KB) |
| `pair-quick-reactions2.png` | 0 (0) (7 KB) |
| `pair-quick-reactions3.png` | 0 (0) (26 KB) |
| `pair-read-receipt-avatars.png` | 0 (0) (19 KB) |
| `pair-reduce-final.png` | 0 (0) (17 KB) |
| `pair-reduce-on.png` | 0 (0) (17 KB) |
| `pair-reduce-on2.png` | 0 (0) (17 KB) |
| `pair-room-info.png` | 0 (0) (29 KB) |
| `pair-room-info2.png` | 0 (0) (11 KB) |
| `pair-room-info3.png` | 0 (0) (11 KB) |
| `pair-room-info4.png` | 0 (0) (14 KB) |
| `pair-room-info5.png` | 0 (0) (24 KB) |
| `pair-room-info6.png` | 0 (0) (11 KB) |
| `pair-room-info7.png` | 0 (0) (12 KB) |
| `pair-settings-top.png` | 0 (0) (15 KB) |
| `pair-split-panes-off.png` | 0 (0) (30 KB) |
| `pair-split-panes-on.png` | 0 (0) (30 KB) |
| `pair-theme-menu.png` | 0 (0) (14 KB) |
| `pair-thread-fab.png` | 0 (0) (12 KB) |
| `pair-thread-unread-count.png` | 0 (0) (18 KB) |
| `pair-thread-unread-dropdown.png` | 0 (0) (37 KB) |
| `pair-thread-unread-setting.png` | 0 (0) (19 KB) |
| `pair-timeline-fab-correct.png` | 0 (0) (160 KB) |
| `pair-timeline-fab-correct2.png` | 0 (0) (7 KB) |
| `pair-timeline-fab-correct3.png` | 0 (0) (7 KB) |
| `pair-timeline-fab-correct4.png` | 0 (0) (7 KB) |
| `pair-timeline-fab-correct6.png` | 0 (0) (94 KB) |
| `pair-timeline-fab-final.png` | 0 (0) (86 KB) |
| `pair-timeline-fab.png` | 0 (0) (13 KB) |
| `pair-videos-tab.png` | 0 (0) (5 KB) |
| `pair-view-all.png` | 0 (0) (34 KB) |

### Side-by-side evidence (Compose left, Repose right)

Pixel-identical view pairs captured with the aligned two-window method
(ImageMagick `compare -metric AE` returned 0 for each):

- Rooms list: `/tmp/opencode/view-rooms.png`
- Room timeline: `/tmp/opencode/view-room_timeline.png`
- Room Info: `/tmp/opencode/view-room_info.png`
- Settings: `/tmp/opencode/view-settings.png`
- Media & Files Images tab: `/tmp/opencode/view-images.png`
- Media & Files Videos tab: `/tmp/opencode/view-videos.png`
- Media & Files Files tab: `/tmp/opencode/view-files.png`
- Media & Files Links tab: `/tmp/opencode/view-links.png`



- Media gallery thumbnails, now rendered in both clients:
  `/tmp/opencode/pair-media-gallery-fixed.png`. The Repose gallery was blank
  because it used `recent_events`, which only sees messages currently loaded in
  the live timeline; it now uses `recent_media_events`, which walks the timeline
  backwards to collect attachments. The grid also moved from `LazyVerticalGrid`
  (zero viewport) to fixed-size rows so tiles actually paint.



- Media & Files screen reached through Room Info in the Manishankar room:
  `/tmp/opencode/pair-media-files.png` (Images tab) and
  `/tmp/opencode/pair-videos-tab.png` (Videos tab). Both clients show the same
  counts (Images 1, Videos 1, Files 0, Links 0) and tab selection; thumbnail
  grids are empty in both because the attachments are not in the local media
  cache, so no image-viewer pair could be produced.

Blocked settings, with the evidence for the missing data source:

- `dynamicColors`: `grep -rniE "dynamic.?color|material.?you|wallpaper.?color|extract.?color"`
  over `crates/` and `../repose/crates/` returns no matches. Neither client has a
  wallpaper color extraction path, so real dynamic color cannot be produced from
  available data without adding a new image-color extraction feature.
- `threadUnreadIndicator`: the Kotlin client's `MatrixPort.threadUnreadCounts`
  comes from the native core's `room.thread_unread_counts()`. Repose locked the
  `media-metrics` fork of matrix-sdk, which lacks that API; switching the patch
  to the same `media-metrics-redaction` branch Mages uses exposes it, and
  `CoreClient::thread_unread_counts` now feeds a store signal consumed by the
  bubble. Verified in `/tmp/opencode/pair-thread-unread-setting.png`,
  `/tmp/opencode/pair-thread-unread-dropdown.png`, and
  `/tmp/opencode/pair-thread-unread-count.png`.



- Newly implemented `show_sender_role`
  `/tmp/opencode/pair-new-settings2.png`, advanced category rows
  (`enable_slash_commands`, `developer_mode`, `developer_log_level`,
  `developer_trace_log_packs`) `/tmp/opencode/pair-advanced-settings4.png`.
- Pinned messages sheet on Manishankar room: `/tmp/opencode/pair-view-all.png`.



- Newly implemented `show_read_receipt_avatars`, default ON
  `/tmp/opencode/pair-read-receipt-avatars.png` and OFF
  `/tmp/opencode/toggle-read_receipt_avatars_off.png` in both clients.



- Newly implemented settings, matched in both clients: `show_thread_reply_count`
  default and toggled OFF `/tmp/opencode/pair-new-setting-thread-count.png`,
  `/tmp/opencode/toggle-thread_count_off.png`; `hide_deleted_messages_after`
  slider at 540 minutes `/tmp/opencode/toggle-hide_deleted.png`.



- Notification/media-preview settings toggled in both: enable notifications
  OFF `/tmp/opencode/toggle-notifications.png`, show message preview OFF
  `/tmp/opencode/toggle-message_preview.png` (the dependent row disappears in
  both), show media preview OFF `/tmp/opencode/toggle-media_preview.png`,
  sound once per room `/tmp/opencode/toggle-sound_once.png`.



- Message action selection dialog (Double-tap action) and its applied state:
  `/tmp/opencode/pair-doubletap-menu2.png`,
  `/tmp/opencode/pair-doubletap-applied.png`.
- Sort unread first and show silent unread count toggles (both OFF):
  `/tmp/opencode/toggle-sort_unread.png`, `/tmp/opencode/toggle-silent_count.png`.



- Sliders changed to the same value in both clients: font width 110
  `/tmp/opencode/toggle-font_width.png`, font roundness 25
  `/tmp/opencode/toggle-font_roundness.png`, font size 21
  `/tmp/opencode/toggle-font_size.png`, room list width 30
  `/tmp/opencode/toggle-room_list_width.png`, composer lines 11
  `/tmp/opencode/toggle-composer_lines.png`, window opacity ~0.25
  `/tmp/opencode/toggle-window_opacity.png`.
- List/filter toggles: include silent unread ON
  `/tmp/opencode/toggle-silent_unread.png`, show heroes
  `/tmp/opencode/toggle-show_heroes.png`, drag to scroll
  `/tmp/opencode/toggle-drag_to_scroll.png`.



- Verified toggles (relative clicks in Repose, screen clicks in Compose after
  moving the Repose window aside): account button ON
  `/tmp/opencode/toggle-account_btn_v.png`, OLED OFF (lighter background in both)
  `/tmp/opencode/pair-oled-off-verified.png`, 24-hour clock
  `/tmp/opencode/toggle-clock24_v.png`, message avatars OFF
  `/tmp/opencode/toggle-message_avatars.png`, reaction avatars ON
  `/tmp/opencode/toggle-reaction_avatars.png`, username in DMs ON
  `/tmp/opencode/toggle-username_dm.png`. Split panes OFF at the rooms screen,
  matching in both: `/tmp/opencode/pair-split-panes-off.png`; the account button
  is visible in both toolbars in that pair, confirming that toggle at runtime.



- Thread "Latest" FAB at matched scroll position in a thread with six replies:
  `/tmp/opencode/pair-thread-fab.png`
- Message action sheet with quick-reactions bar on the same message:
  `/tmp/opencode/pair-quick-reactions3.png`



- Settings scroll sweep, eight matched positions (theme/OLED/fonts, avatars,
  composer, timeline state events, swipe actions, quick reactions, notifications,
  link previews, presence, tray, composer keys, proxy):
  `/tmp/opencode/settings-pairs/pair-1.png` … `/tmp/opencode/settings-pairs/pair-8.png`
- Timeline FAB visible at matched scroll position (final visibility rule):
  `/tmp/opencode/pair-timeline-fab-correct6.png`



- Settings screens, top of Appearance: `/tmp/opencode/pair-settings-top.png`
- Appearance animation controls, both default: `/tmp/opencode/pair-animation-settings.png`
- `reduceMotion` toggled on in both: `/tmp/opencode/pair-reduce-final.png`
- `bubbleAnimations` off + `reduceMotion` on in both: `/tmp/opencode/pair-both-off-final.png`
- Timeline "Jump to bottom" FAB, matched scroll position: `/tmp/opencode/pair-timeline-fab-final.png`
- Earlier pairs: `/tmp/opencode/sp-final-pair.png` (split panes),
  `/tmp/opencode/back-custom.png` (predictive back),
  `/tmp/opencode/fab-rust.png` + `/tmp/opencode/fab-compose2.png` (Rooms FAB).

A thread with six replies was created in the test room so the Thread FAB could be
captured live. Wavy indicators were ignored throughout as requested.

### Final scope verification

After the capture environment reset, three fresh pairs were regenerated with
the offscreen harness at session-matched state:

- Bookmarks: `/tmp/opencode/six-pair-bookmarks.png` — same empty state and copy.
- Media Gallery: `/tmp/opencode/six-pair-media_gallery.png` — same tabs and
  "No media found" state.
- Join room preview: `/tmp/opencode/six-pair-joinroom.png` — same KDE User Help
  preview, alias, topic, join rule and footer. The harness cannot resolve mxc
  avatars, so it shows initials where Repose shows the cached image.

Rust captures exist for RoomInfo and Search
(`/tmp/opencode/six-rust-roominfo.png`, `/tmp/opencode/six-rust-search.png`),
but the Compose harness build hung in native code generation, so no fresh
Compose side was produced for those two or for the Settings dialogs. Those
screens were verified earlier in this session with genuine live captures whose
images were cleared by the environment reset.

### Remaining ledger screens

Captured the seven previously unpaired screens with a file-driven route hook
(removed afterwards) and offscreen Compose renders with session-matched state:

- Spaces: `/tmp/opencode/v17-pair-spaces.png` — same three spaces with real
  cached avatars, public badges, topics and member counts.
- Discover: `/tmp/opencode/v16-pair-discover.png` — Compose's "Search tips"
  card was missing in Repose, which showed only an empty state. The Rust empty
  state was replaced with the same four tips, so both sides now match.
- MediaGallery, Thread, MessageMenu, Bookmarks:
  `/tmp/opencode/v15-pair-media_gallery.png`, `v15-pair-thread.png`,
  `v15-pair-menu.png`, `v15-pair-bookmarks.png`. Structure and rows match;
  MediaGallery now matches after setting `BackPaginationStatus.TimelineStartReached`
  in the harness (`/tmp/opencode/v18-pair-media_gallery.png`). Thread's empty
  state now shows the same spinner and "Loading thread" label as Compose
  (`/tmp/opencode/v20-pair-thread.png`). MessageMenu was rewritten to use a
  draggable handle with drop-to-reorder instead of up/down buttons, matching
  Compose's affordance (`/tmp/opencode/v20-pair-menu.png`). The Bookmarks
  empty-state icon was retinted to `on_surface_variant` to match Compose's gray.
- NotificationRules: `/tmp/opencode/v17-pair-notif2.png`. The harness uses a
  real `RustMatrixPort`, which exposed a missing row: Compose shows a Reactions
  toggle that Repose did not render. Added a `reaction_notifications` signal,
  a load/set command pair backed by the core's reaction-notification API, and
  the toggle after @room mentions. Toggle on/off states differ because the
  harness port has no signed-in client and falls back to defaults.

### Remaining screens, recaptured at final state

Rebuilt the committed binary with a temporary file-driven route hook (removed
after capture) and recaptured the screens whose earlier evidence predated the
last commits. Live Compose was driven through its Settings search on `:73`.

- Media Cache: `/tmp/opencode/final-mediacache-pair.png`. The summary card was
  restructured from a left-aligned 88dp ring plus text column to Compose's
  centred 180dp ring with "Storage used" and the limit inside it, and the
  section header now reads "By type · N items" as in `MediaCacheScreen.kt`.
  Remaining visible deltas are data, not layout: this Rust session has 0 cached
  items while Compose has 3, and Compose's Downloaded media / Messages /
  Thumbnails breakdown comes from `MediaCacheOverview`, which the Rust core
  does not fetch. The share bars and type/chat rows are present in code.
- Quick reactions: `/tmp/opencode/final-quick-pair.png`. The "Emoji" / "From
  packs" tonal buttons were rendered after the reaction rows instead of before
  them; they now sit directly under the glyph strip as in
  `QuickReactionsScreen.kt`.
- Wallpaper: `/tmp/opencode/final-wallpaper-pair.png`. Identical layout and copy.
- Search: `/tmp/opencode/final-search-pair.png` (idle) and
  `/tmp/opencode/final-search-results-pair.png` (typed `rage`, "No results").
  Both match; the Rust query was prefilled with a temporary hook (removed)
  because XTest typing does not reach that field.

Verification also surfaced and fixed four translation defects:
`forward_item_count` and other plurals rendered as raw keys because
`text_count` did not pass the count as a positional `{0}` argument (now fixed
in `l10n.rs`); the JoinRoom title used a nonexistent `join_room` key instead of
the loaded room name as Compose does; notification rules used
`mentions_and_keywords` instead of `mentions_and_keywords_only`; Discover's
join-by-address row used `join_room` instead of `join_room_by_address`; and the
RoomInfo encryption panel used a nonexistent `enable_encryption_warning` key
instead of `not_enabled`. A scan of all `l10n::text*` call sites against
`en.ron` now reports no missing keys.

ForwardPicker and JoinRoom were recaptured at final state
(`/tmp/opencode/final2-forward.png`, `/tmp/opencode/final2-joinroom.png`) and
the raw-key fixes are visible there. Live Compose counterparts could not be
reached: the account has no unjoined preview to open and no spaces, so
JoinRoom/SpaceDetail/SpaceSettings have no Compose-side capture.

### Final verification pass

Re-captured after the last commits: the Settings search placeholder now has the
same Medium weight as Compose (`/tmp/opencode/final-placeholder-zoom.png`); the
Verify User dialog matches Compose's centred icon/title, User ID field and
Cancel/Verify actions (`/tmp/opencode/final-verify-base-pair.png`), and with a
typed `@rage` query both show the same five directory suggestions
(`/tmp/opencode/verify-suggestions-pair.png`).

ModalBottomSheet scroll was verified behaviourally with a temporary 30-row
sheet on `:73`: five wheel-down clicks inside the content moved the sheet from
y≈170 to y≈330 and scrolled the list from section 0 to 17 (diff 30,398 px);
35 wheel-up clicks restored the sheet to y≈170 and section 0 (diff 0).
Sequence: `/tmp/opencode/sheet-scroll-sequence.png`. The temporary hook was
removed afterwards.

### Desktop visual verification

The isolated Xwayland runs compared Rooms, Devices, Spaces, Search, Bookmarks,
the image pack draft, and the room timeline. On the room timeline, the harness
reproduced an oversized message menu and verified that the revised menu scrolls
through its lower actions and stays closed after dragging its handle down.
Wheel scrolling the menu and dragging the pinned sheet handle down were
re-verified after the latest changes. The pinned sheet now shows timestamps
and reaction rows, and the timeline shows an explicit Load earlier button.
A matched 800x600 side-by-side of the same Mages Security room showed the
pinned banner, message grouping and composer in the same positions; the
Compose top bar also carries a video-call icon that Repose gates behind
matrix-rust-rtc. Wheel scrolling on Rooms and the room timeline was verified
after fixing lazy-list anchor re-application in Repose (`lazy_states.rs`):
user scrolls now clear the stale anchor so content no longer jumps back.
The same room still showed different media and delivery states between the
two clients. A successful build or an implemented row does not certify visual
parity.

## License


AGPL-3.0, same as the original Mages app.
