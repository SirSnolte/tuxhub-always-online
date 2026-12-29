# Changelog

All notable changes are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [0.4.1] - 2026-12-29

### Changed

- The service socket, the window, the installation and the backup come from
  the crate that all tuxhub tools share, instead of a copy in this repository.

### Security

- Updated crates with known vulnerabilities. The build uses GitHub Actions
  pinned to commits.
- The setup of the input access says that every program you run can click and
  type afterwards, not only Always Online.
- `uninstall` also removes the shared udev rule, unless Autoclicker is
  installed.

## [0.4.0] - 2026-12-12

### Changed

- The password window of **Set up access** says what the password is for:
  "Allow Always Online to keep you shown as online". The setup installs its
  own polkit action, `io.github.sirsnolte.tuxhub.always-online.input-access`,
  with a fixed helper in `/usr/local/libexec/tuxhub-always-online/` that takes
  no arguments, instead of running a shell command through pkexec.
- Right before the system asks for the password, the window, the page in
  tuxhub and the command line say what it is for, and that the very first
  window still shows a technical command.
- Closing the password window is no longer reported as a failed setup.
- `uninstall` removes the polkit policy and the helpers again, after saying
  that the system will ask for the password. Cancelling keeps them and the
  rest of the uninstall still succeeds.

## [0.3.0] - 2026-12-12

### Changed

- The interface is laid out like the other tuxhub tools: tabs in a top bar
  that stays in place (**Always Online** with the status, **Schedule** and
  **Options**), and the content centred in a column of at most 960 pixels,
  also inside tuxhub, where it used to stick to the left edge.
- **Send an impulse** moved to the **Options** tab. Warnings and errors show
  below the tabs on every tab.

## [0.2.0] - 2026-12-08

### Added

- Backup and restore with tuxhub 0.15.0 or newer (`backup.describe`,
  `backup.export` and `backup.import` on the live interface) with all
  settings, including whether Always Online is switched on.
- `tuxhub-always-online backup export <dir>` and `backup import <dir>` do the
  same without tuxhub. A restore is checked completely before anything
  changes and takes effect at once in a running service.

## [0.1.0] - 2026-11-01

Requires tuxhub 0.7.0 or newer to be used inside tuxhub.

### Added

- Background service that sends one harmless input event from a virtual
  device (`/dev/uinput`) at a fixed interval, so the idle time of the session
  does not reach the away time of Discord, Steam and other apps. Off after
  the installation until it is switched on.
- Two impulses: the key F15 pressed and released, or the pointer moved one unit
  and back.
- Weekly schedule with one window per weekday, windows over midnight, and a
  longest run in hours.
- Window and tuxhub page with the same interface, live interface of tuxhub
  (socket `$XDG_RUNTIME_DIR/tuxhub/always-online.sock`), command line
  (`status`, `on`, `off`, `test`, `setup`), `install` and `uninstall`.
