## v0.3.43

- No user-facing changes were mentioned since previous release


## v0.3.42

- No user-facing changes were mentioned since previous release


## v0.3.41

- No user-facing changes were mentioned since previous release


## v0.3.40

- No user-facing changes were mentioned since previous release


## v0.3.39

- No user-facing changes were mentioned since previous release


## v0.3.38

- No user-facing changes were mentioned since previous release


## v0.3.37

- No user-facing changes were mentioned since previous release


## v0.3.36

- No user-facing changes were mentioned since previous release


## v0.3.35

- No user-facing changes were mentioned since previous release


## v0.3.34

- No user-facing changes were mentioned since previous release


## v0.3.33

- No user-facing changes were mentioned since previous release


## v0.3.32

- No user-facing changes were mentioned since previous release


## v0.3.31

- No user-facing changes were mentioned since previous release


## v0.3.30

- No user-facing changes were mentioned since previous release


## v0.3.29

- No user-facing changes were mentioned since previous release


## v0.3.28

- No user-facing changes were mentioned since previous release


## v0.3.27

- No user-facing changes were mentioned since previous release


## v0.3.26

- No user-facing changes were mentioned since previous release


## v0.3.25

- No user-facing changes were mentioned since previous release


## v0.3.24

- No user-facing changes were mentioned since previous release


## v0.3.23

- No user-facing changes were mentioned since previous release


## v0.3.22

- No user-facing changes were mentioned since previous release


## v0.3.21

- No user-facing changes were mentioned since previous release


## v0.3.20

- No user-facing changes were mentioned since previous release


## v0.3.19

- No user-facing changes were mentioned since previous release


## v0.3.18

- No user-facing changes were mentioned since previous release


## v0.3.17

- No user-facing changes were mentioned since previous release


## v0.3.16

- Revert "chore: pin android sdk in ci"
- Revert "chore: simplify ci workflow"


## v0.3.15

- No user-facing changes were mentioned since previous release


## v0.3.14

- No user-facing changes were mentioned since previous release


## v0.3.13

- No user-facing changes were mentioned since previous release


## v0.3.12

- No user-facing changes were mentioned since previous release


## v0.3.11

- No user-facing changes were mentioned since previous release


## v0.3.10

- No user-facing changes were mentioned since previous release


## v0.3.8

- No user-facing changes were mentioned since previous release


## v0.3.7

- No user-facing changes were mentioned since previous release


## v0.3.6

- No user-facing changes were mentioned since previous release


## v0.3.5

- No user-facing changes were mentioned since previous release


## v0.3.4

- feat: add system tray support
- fix: register web push subscriptions
- fix: complete unified push registration
- fix: keep notification navigation same-origin
- fix: center avatar edit badge and live map controls


## v0.3.3

- No user-facing changes were mentioned since previous release


## v0.3.2

- move the low contrast dimming to another setting (for oled theme)


## v0.3.1

- profile banner (#227)
- Offer the next page when an empty media tab has more
- Choose the release bump type
- Drop the account guard from the password change
- Test the OAuth popup poll decisions
- Align the password change outcome
- media screen pagination (#226)
- Drop a redundant serde_json import
- Clean up IRC imports, backoff and quit reason
- Cover OAuth callback detection with tests
- Tell the user when a voice recording was empty
- Sort per-room image packs like the global list
- Drop the unused device verification request
- Accept verification requests and close finished flows quietly
- Handle a lost SAS start and missing emoji comparison
- Clear the settings editor when it is dismissed from outside
- Keep IME composition alive across composer syncs
- Format the IRC and Nostr changes
- Seek voice messages from the local pointer position
- Lock the chatmail crate's dependencies
- Drop the duplicate MLS key package kind
- Name chatmail reaction senders by address
- Send chatmail HTML beside the body and every attachment
- Let the chatmail crate resolve its own dependencies
- Fix chatmail restore, configure, edit, reactions and history
- Remove IRC reactions that nobody sent anymore
- Only reflect IRC reactions that were sent
- Ignore the callback fragment when matching OAuth redirects
- Keep the account store private and back up only valid sessions
- Keep the stored session file owner-only
- Bound retained Nostr conversation history
- Reset the nick on reconnect and never end CAP during SASL
- Drop the unreachable backup state arm
- End IRC CAP negotiation if registration stalls
- Make the power level error value unambiguous
- Consume IRC label entries when an echo arrives
- Check every call-member event type for the required level
- Answer IRC profiles from cache when offline
- Carry the password change message to the UI
- Report unknown trust instead of fetching contacts for nothing
- Drop a redacted Nostr message locally
- Keep the first nested IRC multiline batch
- Guard thread, share, slash and banner events by their room
- Dedupe re-delivered intents and prune shared files
- Keep the OAuth callback readable and harden share intake
- Accept shared content from Android intents
- Follow the thread-aware edit and react signatures
- Find the reaction timeline in threads too
- Edit emotes and react inside threads
- Evict the oldest Nostr events and drop expired ones first
- Adopt server ids for labelled echoes and disambiguate fallbacks
- Fix duplicated Nostr channel names and ISUPPORT removals
- Honour the History cursor in the Nostr backend
- Drop the duplicate desktop location from the core
- Match the session probe error type
- Accept a device name on password login
- Pass an SSO provider through
- Point the QR registration at Sages
- Run media cache maintenance from the core
- Expose the server, tile server and recovery state
- Add the device, session and fully-read probes
- Treat all IRC channel prefixes as channels
- Clear selected thumbnails and skip unchanged policy saves
- Keep IRC message history in a VecDeque
- Look back two days on the first Nostr inbox fetch
- Fix IRC multiline joining, reconnect supervision and session ids
- Fix the sages-nostr build
- Expire IRC typing, count metadata removals and stop double disconnects
- Signal a resync when IRC events are dropped
- Fill the linear progress indicators
- Keep the IRC login secret out of the server password
- Handle IRC WHOIS replies for profiles and accounts
- Supervise IRC reconnects and cancel them on disconnect
- Track requested caps and share the CAP END decision
- Animate the blocked previews banner
- Animate the split pane detail
- Reset per-connection IRC state on reconnect
- Animate the composer popups, search and room alias
- Keep IRC room membership and topic state current
- Track IRC nick changes in the backend state
- Do not count replayed IRC history as unread
- Look up the read message and clear unread counters
- Drop the dead IRC client when the pump ends
- Fix WHOX fields, IRC ERROR lines, CAP negatives and history cursors
- Chunk SASL payloads and stop after a configured SASL failure
- Harden IRC SASL: abort on bad signature, random nonce and caps counting
- Correlate echoed IRC messages with their local copies
- Restrict stored secret files to the owner
- Match IRC multiline batch closes and keep the line source
- Emit Nostr timeline diffs and track send state
- Keep IRC streams alive after lag and map kick to remove-user
- Fix Matrix multi-attachment, threaded sends and pagination
- Reset upload progress and remove reactions by redacting them
- Harden thread timeline release, send waits, resync and cache writes
- Pick up the call volume and playback fixes
- Keep call capture alive without a mic and ignore output after stop
- Document the audio flush when switching output
- Only ring accepted calls and keep one output selection
- Reset call UI on end and keep the selected output visible
- Keep incoming calls until answered and label them with their room
- Give thread notifications their own tag and open the thread on click
- Drop the unused report flag after the dialog conversion
- Match composer popup inset and settings row metrics to Mages
- Match security dialogs, fields and suggestion rows to Mages
- Match report dialog, row heights and danger spacing to Mages
- Keep notification hints on Linux
- Make desktop location optional and bump audio deps
- Add AppStream metadata for Linux packaging
- Declare the notification action receiver
- Honour notify while room open for suppression and clearing
- Play the notification sound and open the room on desktop notification click
- Merge voice and video call buttons into one menu
- Wire the media auto-download worker to its settings
- Open the room from a web notification and close it on open
- Implement browser notifications on web
- Declare the wake lock permission used by call windows
- Declare Picture-in-Picture support for the main activity
- Handle thread and call parameters in room deep links
- Register UnifiedPush at startup once notifications are allowed
- Request notification permission at startup on Android
- Apply quiet hours and clear stale room notifications
- Align list, thread, gallery and space layouts with Mages
- Match the room info danger rows to Mages
- Match the room info profile header insets and clamps
- Align room info spacing, headers, banners and row metrics with Mages
- Upload the snap with store credentials from the environment
- Use the configured snap store token
- Add AUR and snap packaging with release dispatch


## v0.3.0

- Drop the account guard from the password change
- Test the OAuth popup poll decisions
- Align the password change outcome
- media screen pagination (#226)
- Drop a redundant serde_json import
- Clean up IRC imports, backoff and quit reason
- Cover OAuth callback detection with tests
- Tell the user when a voice recording was empty
- Sort per-room image packs like the global list
- Drop the unused device verification request
- Accept verification requests and close finished flows quietly
- Handle a lost SAS start and missing emoji comparison
- Clear the settings editor when it is dismissed from outside
- Keep IME composition alive across composer syncs
- Format the IRC and Nostr changes
- Seek voice messages from the local pointer position
- Lock the chatmail crate's dependencies
- Drop the duplicate MLS key package kind
- Name chatmail reaction senders by address
- Send chatmail HTML beside the body and every attachment
- Let the chatmail crate resolve its own dependencies
- Fix chatmail restore, configure, edit, reactions and history
- Remove IRC reactions that nobody sent anymore
- Only reflect IRC reactions that were sent
- Ignore the callback fragment when matching OAuth redirects
- Keep the account store private and back up only valid sessions
- Keep the stored session file owner-only
- Bound retained Nostr conversation history
- Reset the nick on reconnect and never end CAP during SASL
- Drop the unreachable backup state arm
- End IRC CAP negotiation if registration stalls
- Make the power level error value unambiguous
- Consume IRC label entries when an echo arrives
- Check every call-member event type for the required level
- Answer IRC profiles from cache when offline
- Carry the password change message to the UI
- Report unknown trust instead of fetching contacts for nothing
- Drop a redacted Nostr message locally
- Keep the first nested IRC multiline batch
- Guard thread, share, slash and banner events by their room
- Dedupe re-delivered intents and prune shared files
- Keep the OAuth callback readable and harden share intake
- Accept shared content from Android intents
- Follow the thread-aware edit and react signatures
- Find the reaction timeline in threads too
- Edit emotes and react inside threads
- Evict the oldest Nostr events and drop expired ones first
- Adopt server ids for labelled echoes and disambiguate fallbacks
- Fix duplicated Nostr channel names and ISUPPORT removals
- Honour the History cursor in the Nostr backend
- Drop the duplicate desktop location from the core
- Match the session probe error type
- Accept a device name on password login
- Pass an SSO provider through
- Point the QR registration at Sages
- Run media cache maintenance from the core
- Expose the server, tile server and recovery state
- Add the device, session and fully-read probes
- Treat all IRC channel prefixes as channels
- Clear selected thumbnails and skip unchanged policy saves
- Keep IRC message history in a VecDeque
- Look back two days on the first Nostr inbox fetch
- Fix IRC multiline joining, reconnect supervision and session ids
- Fix the sages-nostr build
- Expire IRC typing, count metadata removals and stop double disconnects
- Signal a resync when IRC events are dropped
- Fill the linear progress indicators
- Keep the IRC login secret out of the server password
- Handle IRC WHOIS replies for profiles and accounts
- Supervise IRC reconnects and cancel them on disconnect
- Track requested caps and share the CAP END decision
- Animate the blocked previews banner
- Animate the split pane detail
- Reset per-connection IRC state on reconnect
- Animate the composer popups, search and room alias
- Keep IRC room membership and topic state current
- Track IRC nick changes in the backend state
- Do not count replayed IRC history as unread
- Look up the read message and clear unread counters
- Drop the dead IRC client when the pump ends
- Fix WHOX fields, IRC ERROR lines, CAP negatives and history cursors
- Chunk SASL payloads and stop after a configured SASL failure
- Harden IRC SASL: abort on bad signature, random nonce and caps counting
- Correlate echoed IRC messages with their local copies
- Restrict stored secret files to the owner
- Match IRC multiline batch closes and keep the line source
- Emit Nostr timeline diffs and track send state
- Keep IRC streams alive after lag and map kick to remove-user
- Fix Matrix multi-attachment, threaded sends and pagination
- Reset upload progress and remove reactions by redacting them
- Harden thread timeline release, send waits, resync and cache writes
- Pick up the call volume and playback fixes
- Keep call capture alive without a mic and ignore output after stop
- Document the audio flush when switching output
- Only ring accepted calls and keep one output selection
- Reset call UI on end and keep the selected output visible
- Keep incoming calls until answered and label them with their room
- Give thread notifications their own tag and open the thread on click
- Drop the unused report flag after the dialog conversion
- Match composer popup inset and settings row metrics to Mages
- Match security dialogs, fields and suggestion rows to Mages
- Match report dialog, row heights and danger spacing to Mages
- Keep notification hints on Linux
- Make desktop location optional and bump audio deps
- Add AppStream metadata for Linux packaging
- Declare the notification action receiver
- Honour notify while room open for suppression and clearing
- Play the notification sound and open the room on desktop notification click
- Merge voice and video call buttons into one menu
- Wire the media auto-download worker to its settings
- Open the room from a web notification and close it on open
- Implement browser notifications on web
- Declare the wake lock permission used by call windows
- Declare Picture-in-Picture support for the main activity
- Handle thread and call parameters in room deep links
- Register UnifiedPush at startup once notifications are allowed
- Request notification permission at startup on Android
- Apply quiet hours and clear stale room notifications
- Align list, thread, gallery and space layouts with Mages
- Match the room info danger rows to Mages
- Match the room info profile header insets and clamps
- Align room info spacing, headers, banners and row metrics with Mages
- Upload the snap with store credentials from the environment
- Use the configured snap store token
- Add AUR and snap packaging with release dispatch


## v0.2.0

- Give the desktop binary its own target name
- Bump the minor version on release
- Name the desktop binary sages so release packaging finds it


# Changelog

## v0.1.0

- Restore wasm sessions instead of stubbing them out
- Update call screen presentation
- Use FsStorage for wasm session files
- Persist wasm sessions in localStorage
- Keep workflows lean, move CRT flag to cargo config
- Use registry rlobkit-location again
- Install glib and rlobkit sibling for call builds
- Patch rlobkit-location for macOS dispatch2
- Wrap bubbles in split panes and fix Android call types
- Format sources and tidy Android capture
- Start Android call capture with intent media
- Build calls in CI and release
- Wire voice and join call actions
- Match split panes and Discover insets
- Fix wasm OAuth handoff and CI deps
- Bump repose to 0.39.49
- Use max lines for composer height
- Match member sheet and Discover to Mages
- Fix sender name tap and sheet scroll cap
- Fix wasm OAuth popup activation and tracing reinit
- Match viewer chrome insets and padding
- Bump repose to 0.39.47
- Convert remaining panels to sheets
- Add OAuth popup flow on web
- Match message sheet, devices and member sheets
- Prefix room list keys by section
- Match previews, info rows and login gates
- Bump repose to 0.39.45
- Fix seen-by avatar stack height and spacing
- Match member sheet devices list and kick dialog
- Bump repose to 0.39.44
- Use confirm dialog for member moderation
- Move devices back below member actions
- Move devices back above member actions like Mages
- Bump repose to 0.39.43
- move devices below actions
- Bump repose to 0.39.41
- Add member devices section and fix sheet padding
- Fix voice speed sharing, pitch and recorder auto-start
- Hide QR login when server lacks rendezvous
- Bump repose to 0.39.39
- Restore wavy progress indicators like Mages
- Use standard circular spinner like Mages
- Pad login scroller for IME and bump repose
- Bump rlobkit insets tracing
- Let login column grow past keyboard viewport
- Bump repose field reveal fix
- Bump repose tracing
- Track connected account in memory
- Bump repose border fix
- Humanize timeline state events
- Remove tracked device logcats
- Bump repose for field reveal
- Raise web stack size
- Center login title; bump repose
- Keep favourites out of low priority group
- Bump repose to 0.39.28
- Animate message highlight fade
- Wake event loop on web
- Rebuild login on Compose transitions
- Detect OAuth via auth_metadata on web
- Probe homeserver and OS theme on web
- Show unread badges in space detail
- Match composer action banner
- Match composer controls and hero facepile
- Match room list preview details
- Match list avatar sizes and discover rows
- Match avatars and call overlay
- Match scheduled message card
- Bump rlobkit-app-events to 0.8.28
- Fix wasm task spin and timers
- Record push history in developer tools
- Fix gallery share destination
- Retrigger CI
- Match Mages selection top bars
- Match Mages selection bottom bars
- Match Mages join room scaffold
- Import Surface in thread screen
- Match Mages thread top bar
- Remove unused search imports
- Match Mages search loading states
- Match Mages discover chip icons
- Dedupe waveform bars helper
- Fix selection checkbox enabled state
- Match Mages waveform seek bars
- Fix voice bubble play icon size
- Match Mages voice recorder bar
- Fix report sheet children arity
- Fix report sheet compile errors
- Match Mages report room sheet
- Match Mages room info dialogs
- Use filled stop icon in location viewer
- Match Mages filled icons
- Match Mages invite user dialog
- Pin browser login timeout future
- Add futures-util dependency
- wasm sleep via matrix sdk
- Add divider after paste option
- Remove viewer debug print
- wasm local conversions via js date
- fix wasm offset conversion
- fix voice dialog layout calls
- wasm local datetime conversion
- Fix voice dialog delimiters
- Fix voice dialog paren
- Match Mages voice preview dialog
- wasm local now via js date
- Match Mages message info rows
- member action membership
- Fix member sheet compile errors
- Match Mages member actions sheet
- wasm chrono in sages crate
- wasm chrono wasmbind backend
- wasm unix epoch from web-time
- Match Mages generated recovery key dialog
- web-time types and poll long press
- web-time unconditional dep
- Match Mages recovery key dialog
- wasm web-time clock
- Long-press poll create for send later
- trunk build lib artifact
- name sages lib target
- pin rust 1.98 for pages build
- fix member row modifier
- Fix member row compile errors
- fix default run bin name
- rename wasm binary target
- Match Mages member list rows
- Import FontWeight in timeline
- Use outlined decline button for knocks
- Match Mages knock request rows
- trunk build lib artifact
- Bold pinned messages title
- Fix space detail borrow errors
- clone invite save for label
- fix space detail borrows
- Fix invite suggestions members load
- queue pages deploys instead of cancelling
- Use switch for create room public toggle
- Match Mages invite user dialog
- Match Mages add room to space dialog
- pin trunk binary artifact
- wasm helper send bounds and spinner name
- Match Mages space header card
- Show unread badges on space cards
- Use wavy spinner in search field
- wasm request task send bound
- wasm session job capture
- wasm clipboard and session job send
- Unify tinted action helper
- Fix bookmark action borrow
- wasm lifecycle and clipboard
- Match Mages message sheet icons
- wasm platform stubs
- wasm thread and instant fixes
- Fix imports and forward progress guard
- Bump repose to 0.39.18
- Match Mages join room preview
- Match Mages discover paging and colors
- Harden forward progress state
- Match Mages space settings header
- Match Mages room info advanced rows
- wasm task bounds at call sites
- wasm screen task bounds
- Match Mages forward picker progress
- Format sources
- wasm spawn shim in app crate
- Upload debug apk from ci
- wasm client build and search stubs
- Bump repose to 0.39.17
- wasm js features and spawn bounds
- wasm without nokhwa
- Restrict timeline content insets to top
- wasm background loop via spawn_local
- wasm detached task shim
- Fix avatar preview guard unwrap
- wasm matrix sdk features like mages
- wasm tokio features
- fix wasm target dep sections
- wasm without sso loopback server
- wasm tokio and reqwest features
- wasm uuid js feature
- install trunk from binary
- Fix avatar preview handle types
- wasm getrandom 0.4 js feature
- Fix closure captures in picker and breakdown rows
- fix sibling link paths
- Wire trace packs into tracing and avatar preview
- Fix imports from parity rework
- Match Mages create space sheet
- link sibling checkouts
- pages workflow with sibling checkouts
- Fix retention policy field name
- wasm pages deploy
- Match Mages media cache screen
- Fix Rc moves in picker sheets
- Match Mages bookmark rows and loading indicators
- Match Mages section headers and loading states
- Fix compile errors from parity rework
- Match Mages quick reactions pickers
- Match Mages notification rules screen
- Send owned avatar path to session job
- Match Mages wallpaper screen
- Use circular wavy progress in loading spots
- Fix account url deref
- Match Mages room info setting rows
- Match Mages developer tools and about screens
- Fix account url and avatar save compile
- Match Mages security tabs
- Bump repose to 0.39.15
- Use supporting text styles from repose 0.39.15
- adapt list item to published repose
- drop unsupported list item fields
- Match Mages settings rows and text caps
- cancel attachment upload from progress bar
- attach only first dropped file
- restart remaining drivers
- ime guard and manual mark suppression
- seek unread boundary on open
- Do not duplicate lib flag for cargo rapk
- mark-read delay and enter accepts suggestion
- retain unread divider and alt-enter send
- desktop deep links and auth callback
- typing expiry and paste option
- attachment sheet order and page size
- deep link via and login title
- restart drivers after stream end
- composer draft parity
- Select sages package for cargo rapk
- save room drafts
- Hold splash until session restore completes
- Match Mages room row structure
- Match Mages splash icon and library version
- Cap action card subtitle at two lines
- repose 0.39.13
- load full context for event jumps
- bump repose
- normalize voice waveform levels
- platform parity updates
- bump deps and rapk pin
- record voice via dedicated capture thread
- register pushers via unifiedpush gateway
- Bound preview row width so weighted text ellipsizes
- Weight room preview text like Mages
- Pin kotlin-stdlib version for dex
- Bump rlobkit-app-events to 0.8.22
- Use splash theme on Android
- Gate cold start on session restore
- Check out sibling path deps in CI
- Set Repose locale from app translator
- few notification and call type parts, and icon rotation
- platform parity pass
- android build fixes
- location sharing
- core updates
- Fill width on weighted content boxes
- checkpoint current work
- align search placeholder and loading progress with compose
- retry session restore on transient network errors and restore fonts on switch-back
- add camera capture to the attachment sheet
- vendor android certificate verifier with soft-fail revocation
- bump repose to 0.38.19 and rlobkit-dialogs to 0.8.2
- Take repose from the registry
- Use measured lists in rooms and search
- Point at sages-call
- Rename to sages
- Hover drag handle in message menu
- Fade room scroll fab with scale
- Reveal jump highlight and full swipe cap
- Match room row hover and swipe spring
- Alias delayed event APIs to reference names
- Retain thread timelines by reference
- Split search index and profile card APIs
- Port backend parity methods and typed messages
- Restore reference strings and role labels
- Port About and developer tools screens
- Match latest Mages reference behavior
- Reset and mirror message swipes
- Match message and room hover behavior
- follow compose reply swipe while dragging
- add hover feedback to reaction chips and thread badges
- use hairline divider in attachment sheet
- match compose attachment sheet and live reply swipe
- add compose style press feedback to message bubbles
- match compose thread badge and reaction chip styling
- measure timeline content height instead of the fixed item box
- match compose bubble spacing and low priority row width
- match compose message swipe and search hint
- match compose timeline dividers and receipt indicators
- scroll history rows with the timeline and match header order
- place room banners below the top bar like compose
- show compose-style live location banner
- match compose call notification system rows
- add compose-style message swipe actions
- add compose-style room swipe actions
- test the join rule space count subtitle
- match compose read receipt info states
- show verified badge and join rule space count
- match compose read receipt chip metrics
- elevate the floating date chip like compose
- match compose timeline status and chip styling
- add hover feedback to sender names
- match compose day divider styling
- move docs into crate readmes
- implement medium effort halloy irc features
- add hexdroid and halloy style irc backend
- capture and play real call media in mages-re
- integrate call overlay into mages-re
- complete remaining nostr protocol gaps
- fix adversarial review findings in nostr backend
- remove nostr notes from repository
- add nostr backend with protocol feature parity
- make every side by side pair pixel identical
- finalize side by side evidence manifest
- capture remaining views side by side
- list all side by side view evidence
- record pixel identical side by side views
- fix media gallery events and thumbnail grid
- fix parity ledger label
- implement thread unread indicator from matrix sdk counts
- record media files parity and blocked setting evidence
- implement slash commands sender role and developer settings
- implement read receipt avatar setting
- implement thread count and deleted message settings
- verify notification and media preview settings
- sign off missing settings and record action setting pairs
- verify slider and filter settings side by side
- verify additional ui setting toggles side by side
- document additional toggle capture attempts
- record thread fab and sheet parity evidence
- correct scroll fab visibility and extend parity evidence
- align timeline fab with compose and record side by side evidence
- wire animation settings and add timeline thread fabs
- align rooms fab animation with compose
- wire predictive back without nav display
- audit ui settings and fab parity
- migrate navigation to repose back stack
- record regenerated parity pairs
- align space order and add live notification pair
- record final matched discover pair
- align discover directory results with compose
- record additional genuine live pairs
- record genuine live media cache side by side
- match compose byte formatting and live rule states
- align thread loading and message drag handle
- match media cache gradient ring
- tint bookmarks empty icon and record harness fixes
- add reactions toggle to notification rules
- verify remaining ledger screens and align discover tips
- match forward field and verify avatars in matched pairs
- record offscreen harness avatar limitation
- match space settings header and record matched-state pairs
- verify forward selection and clean space settings pair
- verify space screens with synced room data
- close remaining parity verification gaps
- verify space join and forward screens
- format backend crates
- fix parity defects found in final screen verification
- record final suggestion capture
- record final visual and scroll verification
- match verify user dialog and suggestions
- align verify user dialog and search placeholder weight
- align settings dialogs with compose
- align emoji grid spacing and record sas phase evidence
- record matched transition frames and session limits
- update verification parity evidence
- match verification dialog width and bold title
- record search and verification visual evidence
- use controlled value for settings search field
- align verification dialog and settings search animation
- fix security tab scrolling and device list visibility
- focus recovery key field on dialog open
- record live x11 visual verification
- align room info settings rows with compose
- port room info editable settings and permissions sheet
- fix review findings in parity screens
- port media cache selection dialog
- port space settings and room info permission sections
- complete structural screen layout gaps
- align join room and forward picker layouts
- port media cache dashboard and room info sections
- finish screen visual parity pass
- add desktop camera QR scanning
- finish material parity and icon buttons
- Add poll, message, reaction, markdown and format components
- Port rooms screen, account switching and sheet components
- Port login screen, QR and multi-account restore
- Add theme system and Material Symbols
- Add SSO login
- Add desktop app shell
- Clean up mages-core port
- Port mages-core from mages_ffi
- Add FFI port manifest
- Add Cargo.lock
- Scaffold workspace

