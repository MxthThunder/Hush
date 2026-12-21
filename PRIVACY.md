# Hush privacy policy

_Last updated: 21 December 2026 (version 0.3.7)_

Hush is a small Windows app that shows your notifications as custom popups.

## What Hush reads

With your permission (Windows asks you the first time), Hush reads the
notifications Windows receives — the app name, title and text — using Windows'
official notification-access feature. You can turn this off at any time in
**Settings > Privacy & security > Notifications**.

### Sender photos

Some notifications come with a picture of the person who sent them. To show
it, Hush looks up that notification in Windows' own notification list on your
PC (read-only) and loads the picture the app chose. This is the
**Sender photos** setting, on by default, and it stays on your PC. Only
pictures on this PC's own drives are loaded; a picture an app points at on a
network share is ignored, so a notification can't make your PC connect to
someone else's server.

Some apps (like WhatsApp) only give a web link to the picture. Hush downloads
those only if you turn on **Download sender photos** in Customise > Look. It's
**off by default**. When on, Hush downloads just that picture, over a secure
(https) connection, from the address the app itself put in the notification,
and keeps it in memory only. It sends no data of its own with the request.

### One-time codes

If a notification contains a one-time code, the card offers a Copy button. The
code is only put on your clipboard when you click it, and Hush marks it so
Windows keeps it out of clipboard history and the cloud clipboard. If the code
is still on the clipboard a minute later, Hush clears it.

## What Hush stores

- Notification text is **only shown on screen**. It is never saved to disk
  (unless you create the optional `debug-reply` file to troubleshoot Reply).
- Your Hush settings (look, position, per-app rules) and the names of apps that
  have sent notifications are saved on your PC in Hush's own data folder.
- An error log (`hush.log`, kept under 1 MB) may be written in the same folder. It never contains
  notification text.

## What Hush sends

None of your data. Hush has no analytics or tracking, and shows no ads. It
uses the internet for only two things:

- **Update check** (standalone `hush.exe` only; the Store version is updated by
  the Store and never does this). Once a day Hush opens GitHub's "latest
  release" page for Hush to read the newest version number. The request carries
  only Hush's version number (as its user agent); nothing is downloaded or
  installed. Turn it off with **Check for updates** in Customise > Behaviour.
- The optional sender-photo download described above, which is off unless you
  turn it on.

## Removing your data

Uninstall Hush. For the Store version, Windows removes its data folder with
it. For the standalone `hush.exe`, also delete `%APPDATA%\Hush`.

## Contact

Questions: open an issue at https://github.com/MxthThunder/Hush/issues
