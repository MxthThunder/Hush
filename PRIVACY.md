# Hush privacy policy

_Last updated: 17 December 2026_

Hush is a small Windows app that shows your notifications as custom popups.

## What Hush reads

With your permission (Windows asks you the first time), Hush reads the
notifications Windows receives — the app name, title and text — using Windows'
official notification-access feature. You can turn this off at any time in
**Settings > Privacy & security > Notifications**.

## What Hush stores

- Notification text is **only shown on screen**. It is never saved to disk
  (unless you create the optional `debug-reply` file to troubleshoot Reply).
- Your Hush settings (look, position, per-app rules) and the names of apps that
  have sent notifications are saved on your PC in Hush's own data folder.
- An error log (`hush.log`) may be written in the same folder. It never contains
  notification text.

## What Hush sends

Nothing. Hush has no network code. It does not send any data anywhere, has no
analytics or tracking, and shows no ads.

## Removing your data

Uninstall Hush. For the Store version, Windows removes its data folder with
it. For the standalone `hush.exe`, also delete `%APPDATA%\Hush`.

## Contact

Questions: open an issue at https://github.com/MxthThunder/Hush/issues
