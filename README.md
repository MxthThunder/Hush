# Hush

**Compact, rounded, customisable popups for Windows notifications.**
by Freddy Matthew R

Hush replaces Windows' plain notification banners with small pastel cards in the
corner of your screen, with a custom tray menu and a settings window with live
preview. It's a single ~700 KB app written in Rust, and it uses very
little memory. Notification Center still keeps your full notification history.

---

## Download

Grab **`hush.exe`** from the [Releases](../../releases) page, or build it yourself
(see [Building from source](#building-from-source)).

| File | What it is |
|---|---|
| `hush.exe` | The app. This is the only file you need to run it. |
| `hush.toml` | Settings. Created next to the exe on first run, and saved by the settings window. |
| `skins/` | Your own skins (optional). One example skin is included. |
| `src/` | The Rust source code. |

---

## Setup (2 minutes)

1. **Put `hush.exe` in its own folder**, e.g. `C:\Users\<you>\hush\`.
   Its settings file `hush.toml` is created next to it on first run.
2. **Turn on notification access:** go to
   **Settings > Privacy & security > Notifications** and switch on
   **"Allow apps to access your notifications"**.
3. **Run `hush.exe`.** A small app icon appears in the tray (click the
   **^** arrow next to the clock if you can't see it).
4. **Test it:** click the tray icon > **Test**. A lavender card
   should slide in at the bottom-right.
5. **Start automatically:** click the tray icon and turn on **Start with Windows**.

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
| Right-click / middle-click | Closes the card |
| Thin bar | Shows how much time the card has left |

---

## The tray menu

Click the tray icon for a compact pastel menu:

- **On/off switch** in the header to pause popups
- **Skin dots**: one click to switch look
- **Corner picker** and a **Stay** slider for how long cards stay
- Switches for **Hide Windows banners**, **Real app icons**, **Start with Windows**
- **Sound**: click to cycle Off / Soft / Chime / Mail / your own file
- **Test**, **Customise** and **Quit**

It closes when you click outside it or press Esc. Drag its header to move it;
that pins it as a little floating panel (or use the **Pin** button).
Double-click the tray icon to jump straight to Customise.

## Customise (settings window)

Every change shows up instantly in the **live preview** on the right, and is
saved as you go. Click the preview to replay the animation.

| Tab | What you can change |
|---|---|
| **Skins** | 9 built-in skins (Pastel, Bubblegum, Sky pill, Minimal, Midnight, Glass, Neon, Mint, Mono). **Save current look** makes your own skin |
| **Look** | Layout (Card, Pill, Minimal, Bubble), font, width, corners, text sizes, message lines, app badge, real app icons, time bar, clock, shadow |
| **Colours** | Background (with opacity), border, text, secondary text, accent palette |
| **Motion** | Entrance animation (Slide, Pop, Fade, Bounce, Drop), speed, how long cards stay (or until closed), cards at once, sound |
| **Apps** | Per app: its own colour, how long its cards stay, mute it |
| **Behaviour** | Corner, edge gap, gap between cards, what clicks do, hide Windows banners, start with Windows |
| **About** | Edit `hush.toml`, reload, GitHub page, reset to defaults |

## Skins

Skins are small `.toml` files in the `skins` folder next to `hush.exe`.
**Save current look** writes one for you. Share the file, and anyone can drop
it into their own `skins` folder; it shows up in the Skins tab and the menu.

## Settings file

Everything is stored in `hush.toml` next to the exe. You normally don't need to
touch it, but you can edit it and pick **About > Reload settings**. Apps you
haven't customised can also be listed in `ignore_apps` to hide them.

---

## Limits

- Buttons inside other apps' notifications (Reply, Mark as read) can't be used from
  Hush. Windows doesn't allow that. Clicking a card opens the app instead.
- Images inside notifications aren't shown, only the app name, title and text.
- Emojis show in black and white.
- The Glass skin is see-through but can't blur what's behind it.
- If something goes wrong, check `hush.log` in the same folder.

## Uninstall

Tray > turn off **Start with Windows**, then tray > **Quit**, and delete the
folder.

---

## Building from source

Needs Rust (https://rustup.rs). From the repo folder:

```
cargo build --release
```

The app is written in Rust using Microsoft's `windows` crate:
`UserNotificationListener` reads notifications, Direct2D and DirectWrite draw the
cards, the menu and the settings window, and a WinEvent hook hides Windows' banner.
