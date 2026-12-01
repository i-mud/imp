# Changelog

This file records notable user-facing changes to Imp.

Release versions use semantic versioning. Development slices and their
descriptive Git tags remain historical implementation milestones rather than
public release versions.

## [Unreleased]

No changes yet.

## [0.13.0] - 2026-12-01

### Bug Fixes

- **installer:** accept the stock systemd user-unit layout ([86ea9d7](https://github.com/i-mud/imp/commit/86ea9d7899ac516391efa54a29a34b630d63078d))
- **installer:** fail closed on unsafe fresh installs and recovery ([4b5f672](https://github.com/i-mud/imp/commit/4b5f672a1bc1fc28d92a3e3c616d2d28bd992717))

### Features

- **installer:** serialize installs and add fresh-only mode with reports ([441b732](https://github.com/i-mud/imp/commit/441b7323520025c4fbf227ee82f3be9e9fe8e078))

## [0.12.0] - 2026-11-29

### Features

- simplify remote server installation and onboarding ([ddc7426](https://github.com/i-mud/imp/commit/ddc7426907a1cfcf4bb17cf490cc4e96fb754e05))

## [0.11.0] - 2026-11-29

### Features

- switch managed SSH connections without restarting ([2e82b1d](https://github.com/i-mud/imp/commit/2e82b1d3beb7e97af49adce2ad3f9a02950525a7))

## [0.10.0] - 2026-11-29

### Bug Fixes

- reject stale connection saves before admission ([86724ef](https://github.com/i-mud/imp/commit/86724ef5cbb71cd9e42e727afe1a9ce12115a4bd))

### Features

- apply Local External and Direct connections without restarting ([c9b3bf9](https://github.com/i-mud/imp/commit/c9b3bf9abf3f10cdd3fde9a137ee29efd7a2942d))

## [0.9.0] - 2026-11-28

### Features

- simplify Direct WSS setup with connection codes ([0675387](https://github.com/i-mud/imp/commit/0675387d1582f94264fcb401f5d586c9742c0218))

## [0.8.0] - 2026-11-28

### Bug Fixes

- block connection changes after unconfirmed SSH retirement ([7d8c3f4](https://github.com/i-mud/imp/commit/7d8c3f4cecf1e5168eb1d094f719cfd385f2288b))

### Features

- verify Managed SSH connections before saving ([1054d05](https://github.com/i-mud/imp/commit/1054d051ed778a6cbdae882d498388d50b1fb2d3))

## [0.7.0] - 2026-11-27

### Features

- configure Managed SSH with server login details ([7de3953](https://github.com/i-mud/imp/commit/7de39537c1f3cd600009d12c6ab9673a19280f58))

## [0.6.0] - 2026-11-27

### Features

- simplify connection setup around player intent ([6e680ec](https://github.com/i-mud/imp/commit/6e680ecdeb6047b93188797b52fcb06d61a1fa64))

## [0.5.4] - 2026-11-26

### Bug Fixes

- bind stored Direct credentials to their endpoint ([95c5f7e](https://github.com/i-mud/imp/commit/95c5f7e375a5fcbae763bd2b945e1068700bae05))
- preserve actionable Managed SSH target validation ([5b31248](https://github.com/i-mud/imp/commit/5b312481e7b797852ee4b9d00ea0b422f60ff01a))

## [0.5.3] - 2026-11-25

### Bug Fixes

- separate HUD card headers and dismiss successful action feedback ([34a2238](https://github.com/i-mud/imp/commit/34a223865afde109794d5e97bd96926b4682c6da))

## [0.5.2] - 2026-11-25

### Bug Fixes

- wrap expanded HUD actions and keep Manage above scrolling lists ([6d84cd9](https://github.com/i-mud/imp/commit/6d84cd9e55120937c8a30abc9798abc1f6f5eff3))

## [0.5.1] - 2026-11-24

### Bug Fixes

- **desktop:** keep HUD feedback readable and restore save focus ([4f4ca07](https://github.com/i-mud/imp/commit/4f4ca079fe04db2aae3126e6ac63fd407ed70e4b))

## [0.5.0] - 2026-11-24

### Bug Fixes

- refine HUD navigation and confirm window exit inline ([477d8bf](https://github.com/i-mud/imp/commit/477d8bf940c41e04654a9a35ed105c56fa658306))

### Features

- manage alerts and actions from contextual HUD panels ([7b41ad0](https://github.com/i-mud/imp/commit/7b41ad07faf9a417a6367824446abe99d28d0393))

## [0.4.7] - 2026-11-24

### Bug Fixes

- size expanded HUD from intrinsic content ([af70450](https://github.com/i-mud/imp/commit/af7045046bb9d380713ad4c5dd625d523817619e))

## [0.4.6] - 2026-10-30

### Bug Fixes

- clarify installation completion and preservation messages ([#52](https://github.com/i-mud/imp/issues/52)) ([a52fa9e](https://github.com/i-mud/imp/commit/a52fa9e6fe9c8ede0b8f1eb7c83c94e0169e14d9))

## [0.4.5] - 2026-10-29

### Bug Fixes

- recover retained legacy Direct edges safely ([#51](https://github.com/i-mud/imp/issues/51)) ([71c7bf0](https://github.com/i-mud/imp/commit/71c7bf0b7653cdfef23122da22fd5374cc40ef6b))

## [0.4.4] - 2026-10-28

### Bug Fixes

- classify Direct NAT preflight failures correctly ([6e849e4](https://github.com/i-mud/imp/commit/6e849e4ea4bbb3323f1116c1fc5537cf342c635f))

## [0.4.3] - 2026-10-21

### Bug Fixes

- warn before discarding Direct credentials ([58c0b19](https://github.com/i-mud/imp/commit/58c0b19279f6f9d84bdea7bbcd11a0279b2305b1))

## [0.4.2] - 2026-10-19

### Bug Fixes

- make TinyFugue startup onboarding explicit and early ([#48](https://github.com/i-mud/imp/issues/48)) ([9e78b09](https://github.com/i-mud/imp/commit/9e78b09628af0655e7a60927bb0062e8dfae1ac4))

## [0.4.1] - 2026-10-17

### Bug Fixes

- ignore empty address entries in Direct edge DNS preflight ([985111b](https://github.com/i-mud/imp/commit/985111b8cdf4c385970f269055973c953e335284))

## [0.4.0] - 2026-10-15

### Bug Fixes

- restore TinyFugue feed context after restart ([5c1742b](https://github.com/i-mud/imp/commit/5c1742b6efff03bfe4c07e8c17a502de21417d09))

### Features

- ship self-contained Linux server runtime with literal Direct edge routing ([5687cba](https://github.com/i-mud/imp/commit/5687cba5cb70405cf781a02b84797433927c62cb))

## [0.3.2] - 2026-10-06

### Bug Fixes

- prevent Windows Mudlet provisioning recursion ([18844cf](https://github.com/i-mud/imp/commit/18844cfee7e27a32d421156f5d61d9bf21f34fc0))

## [0.3.1] - 2026-10-06

### Bug Fixes

- support private-group Direct WSS parents ([30cb46c](https://github.com/i-mud/imp/commit/30cb46ca1fb157ce8b28e155b92bdaacf0ebda87))

## [0.3.0] - 2026-10-06

### Features

- add Direct WSS provisioning ([21ac531](https://github.com/i-mud/imp/commit/21ac531f55398882089b071094b7db64ffb81764))

## [0.2.8] - 2026-10-05

### Bug Fixes

- validate action broker result timeout ([a98d1ca](https://github.com/i-mud/imp/commit/a98d1ca43028ed698ebf8a0373f0ab640a56aa8c))

## [0.2.7] - 2026-10-05

### Bug Fixes

- make shared UI client-neutral and accessible ([b513e7e](https://github.com/i-mud/imp/commit/b513e7edbb0d235db14936ddd017a9346e518e4e))

## [0.2.6] - 2026-10-05

### Bug Fixes

- contain desktop-owned native runtimes ([dd49555](https://github.com/i-mud/imp/commit/dd49555cec3986ce58f31ba7b8fd562e2c0a057e))

## [0.2.5] - 2026-10-04

### Bug Fixes

- harden relay diagnostics and version identity ([fcb1bdc](https://github.com/i-mud/imp/commit/fcb1bdcb4b3fcb2cdbb5bf56e8d2bac0084e4237))

## [0.2.4] - 2026-10-04

### Bug Fixes

- isolate slow relay subscribers ([edb486c](https://github.com/i-mud/imp/commit/edb486cbfb39faabfb11828ef67ede5ec0d038b4))

## [0.2.3] - 2026-10-03

### Bug Fixes

- keep selected feeds live on unchanged state observations ([6384e56](https://github.com/i-mud/imp/commit/6384e56b68413be3cccb152ce6e8d4c9f40a3bb1))

## [0.2.2] - 2026-10-03

### Bug Fixes

- enforce atomic bounded input rejection across adapters and relay ([41687db](https://github.com/i-mud/imp/commit/41687dbc824f8d3300ee27f987798c1943ffb6fc))

## [0.2.1] - 2026-10-02

### Bug Fixes

- version all Python release packages ([8f85a95](https://github.com/i-mud/imp/commit/8f85a9595b3778a558abeb7e89212d15eb84875c))

## [0.2.0] - 2026-10-02

### Bug Fixes

- bound Mudlet action acknowledgement ([69ced20](https://github.com/i-mud/imp/commit/69ced2038073af5fbc642a0aacf938232308f408))
- bundle shared adapter runtime ([7aca2b0](https://github.com/i-mud/imp/commit/7aca2b0b1d6943b6847928d0bcb0b69b21e68e4b))
- tolerate local node startup health race ([98159af](https://github.com/i-mud/imp/commit/98159af50915605609cda4720e01f1844ed288a6))

### Features

- add local connection mode ([4e94d60](https://github.com/i-mud/imp/commit/4e94d604bba2373bb761349ad8768b0af1a27dae))
- add Mudlet adapter lifecycle ([6767346](https://github.com/i-mud/imp/commit/6767346b58c4c21ba2f2de32ad2b09f37f45e9b4))
- add trusted Mudlet actions ([a00163c](https://github.com/i-mud/imp/commit/a00163c33a6ab279592846edf3c9e35621335b89))
- complete client-neutral local node transport ([a2a8318](https://github.com/i-mud/imp/commit/a2a8318cb9dd45d2848ff90af6ceeb8a635438dd))
- provision Mudlet helper from desktop ([7a96656](https://github.com/i-mud/imp/commit/7a96656f2576f3a0f8b3f98f5cdac1ad77d21bb5))
- publish Mudlet state to local node ([5d9e072](https://github.com/i-mud/imp/commit/5d9e0728a8357f0ace75791753b19edabca1dd35))
- supervise local Imp node ([21decf7](https://github.com/i-mud/imp/commit/21decf739453fba091776ca6df32162b6766c5dc))

## [0.1.0] - 2026-09-29

First alpha release of Imp — Interactive MUD Peripheral.

### Added

- Always-on-top Tauri desktop HUD with compact and expanded layouts, System,
  Dark, and Light themes, tray controls, and persisted window position.
- Compact layout and System theme as the fresh-install defaults.
- Normalized character HP, mana, movement, identity, and target-health display
  sourced from TinyFugue GMCP.
- External SSH, managed SSH, and authenticated Direct WSS desktop transports.
- Native Connection settings for configuring all three transport modes without
  manually editing application configuration.
- Managed SSH supervision with bounded reconnect, existing-relay adoption, and
  takeover when an adopted forward disappears.
- Authenticated Direct WSS gateway that leaves the Imp relay loopback-only.
- Configurable desktop alerts for vitals and received text, with sound and
  native notifications.
- Configurable outbound action shortcuts for operator-defined MUD commands.
- Context-bound outbound delivery tied to the active TinyFugue session, world,
  and connection generation.
- VPS user services for the relay, TinyFugue feed, and authenticated gateway.
- Versioned Linux x86_64 server bundle with an offline wheelhouse, internal and
  external checksum verification, idempotent per-user installation, stable
  runtime paths, and failed-activation rollback.
- Tag-driven release publishing of the server archive and checksum alongside
  the Windows desktop installer.
- Transient selected-world received-text delivery for alert evaluation.
- Deterministic protocol validation and shared cross-language fixtures.

### Reliability and safety

- Malformed protocol input fails closed without partially applying state.
- The relay remains restricted to loopback and cannot be configured for a
  public bind.
- Direct WSS authenticates before opening an upstream relay connection and
  exposes only the desktop-facing state/action boundary.
- Pairing credentials are kept out of URLs, WebView local storage, build-time
  configuration, and ordinary diagnostics.
- Outbound actions are never queued, retried, or replayed after rejection or
  connection loss.
- TinyFugue action delivery rechecks the exact live context immediately before
  sending and never retargets stale work to another world.
- Managed SSH never kills an unrelated process occupying its local port and
  owns only the child process it spawned.
- Windows release builds start the managed SSH child without opening a
  persistent console window.
- Exiting Imp terminates the managed SSH child it owns instead of leaving
  an orphaned `ssh.exe` process.

### Initial release limitations

- The supported prebuilt desktop release target is Windows x64.
- The Windows alpha installer is unsigned and may trigger Windows SmartScreen
  warnings.
- Linux and macOS remain source-build desktop targets without native desktop
  release acceptance for `v0.1.0`.
- The prebuilt server bundle target is Linux x86_64 with CPython 3.12 and
  `systemd --user`.
- TinyFugue is the supported MUD client integration and remains
  operator-installed.
- The currently verified normalization mappings are based on AVATAR GMCP;
  broader MUD normalization remains future work.
- Direct WSS TLS reverse-proxy configuration, certificate management, and
  server-side pairing-token provisioning remain operator-managed.
- Application auto-update and pairing-token rotation UX are not included.

For the current implementation and verification evidence, see
[`docs/status.md`](docs/status.md). Planned work and release acceptance live in
[`docs/roadmap.md`](docs/roadmap.md).
