# Hush privacy policy

_Last updated: 23 December 2026 (version 1.0.0)_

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

### What's playing (the island)

If the island is on, Hush reads what Windows already shows in its media
controls for Spotify, Apple Music, Media Player (and other apps, if you turn
them on): the song, artist, album cover, length and position. It's used only to
draw the island and is never saved or sent anywhere. Play, pause, skip, shuffle,
repeat and seeking are sent to the app through the same Windows controls your
keyboard's media keys use. Hush never listens to audio.

### Calls

When a notification is an incoming call, the island shows the caller's name
and picture from that notification. Answer and Decline press the matching
buttons on the call's own notification, through Windows' accessibility
interface.

WhatsApp (and sometimes Discord) rings in a small window of its own instead.
While calls on the island are on, Hush checks about once a second whether one
of those apps has such a window open, and reads the names of its buttons and
the caller's name shown in it, through the same accessibility interface. It
never looks inside the apps' main windows or your chats. The caller's name is
only shown on the island; the log records just the button names. Turn this off
with Customise > Island > Calls.

Hush never listens to or records calls.

## What Hush stores

- Notification text is **only shown on screen**. It is never saved to disk
  (unless you create the optional `debug-reply` file to troubleshoot Reply).
- **History** keeps your last 100 notifications **in memory only**, so you
  can look back at them. It's never written to disk and is gone when Hush
  quits. You can clear it, or turn it off, in Customise > History.
- Your Hush settings (look, position, per-app rules) and the names of apps that
  have sent notifications are saved on your PC in Hush's own data folder.
- A log (`hush.log`, kept under 1 MB) is written in the same folder. It notes
  when Hush starts (its version and your Windows version) and any errors. It
  never contains notification text. It stays on your PC: "Copy log" in
  Customise > About puts it on your clipboard only when you press it, for you
  to paste into a bug report if you want to.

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
