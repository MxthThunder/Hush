# Hush

**Compact, rounded, customisable popups for Windows notifications.**
by Freddy Matthew R

Hush replaces Windows' plain notification banners with small pastel cards in the
corner of your screen. It's a single ~500 KB app written in Rust, and it uses very
little memory. Notification Center still keeps your full notification history.

---

## Download

Grab **`hush.exe`** from the [Releases](../../releases) page, or build it yourself
(see [Building from source](#building-from-source)).

| File | What it is |
|---|---|
| `hush.exe` | The app. This is the only file you need to run it. |
| `hush.toml` | Settings (colours, size, position and so on). Created automatically on first run if missing. |
| `src/` | The Rust source code. |

---

## Setup (2 minutes)

1. **Put `hush.exe` in its own folder**, e.g. `C:\Users\<you>\hush\`.
   Its settings file `hush.toml` is created next to it on first run.
2. **Turn on notification access:** go to
   **Settings > Privacy & security > Notifications** and switch on
   **"Allow apps to access your notifications"**.
3. **Run `hush.exe`.** A small white app icon appears in the tray (click the
   **^** arrow next to the clock if you can't see it).
4. **Test it:** right-click the tray icon > **Show a test popup**. A lavender card
   should slide in at the bottom-right.
5. **Start automatically:** right-click the tray icon > **Start with Windows**.

Windows may show a SmartScreen warning the first time, because the app isn't signed.
Click **More info > Run anyway**.

---

## How it works

- When any app sends a notification, Hush shows its own card.
- **Windows' own banner is pushed off-screen automatically**, so you only see
  Hush's card. The notification still goes into Notification Center (click the
  clock) as normal.
- **Don't use Do not disturb.** With it on, Windows holds notifications back and
  Hush doesn't get them either.

## Using the cards

| Action | What happens |
|---|---|
| Hover | Pauses the timer and shows a close (x) button |
| Left-click | Opens the app that sent the notification |
| Right-click / middle-click | Dismisses the card |
| Thin bar at the bottom | Shows how much time the card has left |

## Tray menu (right-click the tray icon)

- **Show a test popup**
- **Pause popups**: stop showing cards for a while
- **Start with Windows**: run automatically when you log in
- **Edit settings** / **Reload settings**
- **Windows notification settings**
- **Quit Hush**

---

## Customising

Open `hush.toml` (tray > **Edit settings**), change values, save, then tray >
**Reload settings**. No restart needed.

**Appearance**

| Setting | What it does | Default |
|---|---|---|
| `width` | Card width in px | `340` |
| `corner_radius` | 0 = square, 14 = soft, 22 = very round | `14` |
| `font` | Any installed font | `Segoe UI Variable Text` |
| `title_size`, `body_size` | Text sizes | `13.5`, `12.5` |
| `body_lines` | Max lines of message text | `2` |
| `show_avatar` | Coloured circle with the app's first letter | `true` |
| `show_progress` | Time-left bar | `true` |
| `show_time` | Time in the corner | `true` |
| `background`, `border`, `text`, `muted` | Colours, `#rrggbb` or `#rrggbbaa` | Pastel theme |
| `accents` | Avatar/bar colours, picked per app | Pastel palette |

A dark theme is included in the settings file. Uncomment those lines to use it.

**Behaviour**

| Setting | What it does | Default |
|---|---|---|
| `position` | `bottom-right`, `top-right`, `bottom-left`, `top-left` | `bottom-right` |
| `margin` | Distance from the screen edge | `14` |
| `gap` | Space between stacked cards | `8` |
| `duration_secs` | How long a card stays | `5` |
| `max_visible` | Most cards shown at once | `4` |
| `open_app_on_click` | Left-click opens the app | `true` |
| `remove_from_windows_on_dismiss` | Also clear it from Notification Center | `false` |
| `ignore_apps` | Apps to skip, e.g. `["WhatsApp"]` | none |
| `hide_windows_banners` | Push Windows' own banner off-screen | `true` |
| `windows_banner_titles` | Banner window title (change if Windows isn't in English) | `["New notification"]` |

**Tip:** to keep WhatsApp's quick-reply banner, add it to `ignore_apps` and set
`hide_windows_banners = false`.

---

## Limits

- Buttons inside other apps' notifications (Reply, Mark as read) can't be used from
  Hush. Windows doesn't allow that. Clicking a card opens the app instead.
- Images inside notifications aren't shown, only the app name, title and text.
- Emojis show in black and white.
- If something goes wrong, check `hush.log` in the same folder.

## Uninstall

Tray > uncheck **Start with Windows**, then tray > **Quit Hush**, and delete the
folder.

---

## Building from source

Needs Rust (https://rustup.rs). From the repo folder:

```
cargo build --release
```

The app is written in Rust using Microsoft's `windows` crate:
`UserNotificationListener` reads notifications, Direct2D and DirectWrite draw the
cards, and a WinEvent hook hides Windows' banner.
