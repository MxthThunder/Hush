# Hush

**Compact, rounded, customisable popups for Windows notifications.**
by Freddy Matthew R

Hush replaces Windows' plain notification banners with small pastel cards in the
corner of your screen, with a custom tray menu and a settings window with live
preview. It's a single ~700 KB app written in Rust, and it uses very
little memory. Notification Center still keeps your full notification history.

<p align="center">
  <img src="docs/hush-demo.gif" width="680" alt="A Hush card slides in at the corner of the screen, opens when the mouse hovers over it, and a reply is typed and sent right from the card">
</p>

<p align="center">
  <img src="docs/skins.png" width="820" alt="Nine built-in skins: Pastel, Bubblegum, Sky pill, Minimal, Midnight, Glass, Neon, Mint and Mono">
</p>

<table align="center">
  <tr>
    <td><img src="docs/customise.png" width="520" alt="The Customise window, with skins on the left and a live preview on the right"></td>
    <td><img src="docs/menu.png" width="250" alt="The pastel tray menu with skin tiles, position picker and switches"></td>
  </tr>
</table>

---

## Download

**Just one file:** download **[`hush.exe`](../../releases/latest/download/hush.exe)**
from the [latest release](../../releases/latest). That's it — no installer, nothing else to grab.

Or install it with a command:

| | |
|---|---|
| **Scoop** | `scoop bucket add hush https://github.com/MxthThunder/scoop-hush` then `scoop install hush` |
| **winget** | `winget install MxthThunder.Hush` (once [the submission](https://github.com/microsoft/winget-pkgs/pull/509496) is approved) |

On first run Hush creates its data folder at **`%APPDATA%\Hush`**
(paste that into File Explorer's address bar to open it):

| Created automatically | What it is |
|---|---|
| `hush.toml` | Your settings, saved by the Customise window. |
| `skins\` | Your own skins. Comes with one example, "Lavender pill". |
| `hush.log` | Error log, only written if something goes wrong. |

Because your settings live in AppData, you can move or replace `hush.exe`
(for example, when updating) without losing them. Settings from older versions
that were kept next to the exe are copied over automatically.

Want to build it yourself instead? See [Building from source](#building-from-source).

---

## Setup (2 minutes)

> Using an older Hush or notipop? Quit it from its tray icon first.

1. **Put `hush.exe` somewhere it can stay**, e.g. `C:\Users\<you>\Hush\`.
   (Your settings are kept separately in `%APPDATA%\Hush`.)
2. **Run `hush.exe`** and click **Allow** when Windows asks to let Hush read
   your notifications. (If you missed it: **Settings > Privacy & security >
   Notifications** > turn on **"Allow apps to access your notifications"**.)
3. **Find the tray icon.** A small app icon appears in the tray (click the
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
- **Do not disturb:** while Windows' Do not disturb or a Focus session is on,
  Hush stays quiet too. See [Do not disturb](#do-not-disturb) below.

## Using the cards

| Action | What happens |
|---|---|
| Hover | Pauses the timer, **grows the card to show the whole message**, and shows **Reply** and **Open app** buttons |
| Reply | Opens a reply box right in the card: type, press **Enter** (or Send) and it's sent. Esc cancels, Ctrl+V pastes |
| Open app / left-click | Opens the app that sent the notification |
| Copy 482913 | On cards with a one-time code (OTP), copies the code in one click |
| x / right-click / middle-click | Closes the card |
| Thin bar | Shows how much time the card has left |

### Keyboard shortcuts

| Keys | What happens |
|---|---|
| **Ctrl+Shift+Alt+X** | Close every card (they stay in Notification Center) |
| **Ctrl+Shift+Alt+R** | Start typing a reply to the newest chat card |
| **Ctrl+Shift+Alt+Q** | Pause or resume popups |

Change them under `[shortcuts]` in `hush.toml` (for example
`quiet = "Win+Shift+H"`), leave one empty to turn it off, or switch them all off
in Customise > Behaviour. If another app already uses a combination, Hush tells
you once. (Before 0.3.7 these were Ctrl+Alt+X/R/Q, which is the same as AltGr
on many keyboards and could block typing characters like "@"; Hush moves
anyone still on those over automatically.)

### One-time codes

When a message has a verification code ("704215 is your OTP"), the card's first
button becomes **Copy 704215**. Click it and the code is on your clipboard,
ready to paste, and the card closes. The code is kept out of Windows'
clipboard history (Win+V) and cloud clipboard, and Hush clears it from the
clipboard after a minute if it's still there. Amounts, phone numbers, dates
and years are ignored. Turn it off in Customise > Behaviour.

<p align="center">
  <img src="docs/otp.png" width="620" alt="A bank OTP card with a Copy 704215 button, and the same card showing Copied">
</p>

### Replying

Press **Reply** on a chat app's card (WhatsApp, Telegram, Teams, Phone Link…)
and a reply box opens inside the card. Type, press **Enter**, and it shows
"Sent ✓". It usually takes about half a second.

Windows only lets its own panels use an app's Reply box, so Hush sends through
it behind the scenes: it opens Notification Center off-screen, puts your text
in that notification's Reply box and presses its Send button, using Windows'
accessibility interface (the one screen readers use). Then your previous window
gets focus back. If it can't send, the card says "Not sent" and keeps your
text, so nothing is lost: press Enter to try again.

### App icons and sender photos

Each card shows the app's own logo, sized to fill its spot. Plain black or white
logos get a soft tile behind them when they'd be hard to see on your skin.

When a notification includes a picture of the sender (Teams, Chrome sites and
many chat apps do), the card shows it as a round photo with the app's logo as a
small badge. WhatsApp only gives a web link to the photo, so those show up only
if you turn on **Download sender photos** in Customise > Look (off by default).

## Auto skin

Pick the **Auto** skin and Hush follows Windows: light cards in light mode, dark
cards in dark mode, tinted with your Windows accent colour. Change the theme or
accent in Windows Settings and the cards change with it, straight away.

<p align="center">
  <img src="docs/auto-skin.png" width="620" alt="The Auto skin in light and dark mode, with a blue and a rose accent">
</p>

## Do not disturb

When Windows' **Do not disturb** or a **Focus** session is on (or you're
presenting or in a full-screen game), Hush stays quiet too. Notifications still
go to Notification Center. The tray menu shows "Do not disturb is on" while
that's the case. Turn off **Customise > Behaviour > Follow Do not disturb** if
you want Hush cards anyway.

---

## The tray menu

Click the tray icon for a compact pastel menu:

- **On/off switch** in the header to pause popups
- **Skin tiles**: a mini card in each skin's own look; one click to switch
- **Position picker** (9 spots: top, middle or bottom × left, centre or right) and a **Stay** slider
- Switches for **Hide Windows banners**, **Real app icons**, **Start with Windows**
- **Sound**: click to cycle Off / Soft / Chime / Mail / Pop / your own file (WAV, MP3, WMA or M4A)
- **Test**, **Customise** and **Quit**
- When a newer Hush is out, a strip at the bottom says so; click it to get it

It closes when you click outside it or press Esc. Drag its header to move it;
that pins it as a little floating panel (or use the pin button next to the switch).
Double-click the tray icon to jump straight to Customise.

## Customise (settings window)

Every change shows up instantly in the **live preview** on the right, and is
saved as you go. Click the preview to replay the animation.

| Tab | What you can change |
|---|---|
| **Skins** | 10 built-in skins (Pastel, Bubblegum, Sky pill, Minimal, Midnight, Glass, Neon, Mint, Mono, Auto). **Save current look** makes your own skin |
| **Look** | Layout (Card, Pill, Minimal, Bubble), font, width, corners, text sizes, message lines, app badge, real app icons, sender photos, time bar, clock, shadow |
| **Colours** | Background (with opacity), border, text, secondary text, accent palette |
| **Motion** | Entrance animation (Slide, Pop, Fade, Bounce, Drop), speed, how long cards stay (or until closed), cards at once, sound |
| **Apps** | Per app: its own colour, how long its cards stay, mute it |
| **Behaviour** | Position (any of 9 spots), edge gap, gap between cards, what clicks do, hide Windows banners, start with Windows, Copy button for codes, keyboard shortcuts, update check |
| **About** | Edit `hush.toml`, reload, GitHub page, reset to defaults |

## Skins

Skins are small `.toml` files in `%APPDATA%\Hush\skins`.
**Save current look** writes one for you. Share the file, and anyone can drop
it into their own `skins` folder; it shows up in the Skins tab and the menu.

## Settings file

Everything is stored in `%APPDATA%\Hush\hush.toml`. You normally don't need to
touch it, but you can edit it and pick **About > Reload settings**. Apps you
haven't customised can also be listed in `ignore_apps` to hide them.

---

## Limits

- Other buttons inside apps' notifications (Mark as read, Like) can't be pressed
  from a Hush card. Use Reply or Open app instead.
- Big pictures inside notifications (like screenshots) aren't shown. Sender
  photos are.
- The Glass skin is see-through but can't blur what's behind it.
- If something goes wrong, check `%APPDATA%\Hush\hush.log`.

## Privacy & safety

- Hush runs entirely on your PC and sends none of your data anywhere. It uses
  the internet for just two things:
  - **Check for updates** (on in `hush.exe`, not in the Store version): once a
    day it asks GitHub which Hush release is the latest. Nothing is downloaded
    or installed; you just get a note. Turn it off in Customise > Behaviour.
  - **Download sender photos** (off unless you turn it on): it downloads a
    sender's picture from the web link the app put in its own notification.
- It reads notifications only through Windows' official notification access,
  which you switch on and can switch off at any time in Settings.
- Notification text is never written to disk. `hush.log` only records errors.
- Full privacy policy: [PRIVACY.md](PRIVACY.md).
- It needs no admin rights. The only system change is the optional
  **Start with Windows** entry in your own (current user) startup list.
- While the tray menu is open, Hush watches mouse clicks (not keys) so it can
  close when you click elsewhere. That stops as soon as the menu closes.
- Only Windows' own system folder is used for loading system DLLs, and cards
  only ever open the app that sent them.
- The exe isn't code-signed, so SmartScreen may warn the first time. The source
  is all here, and the release exe is built by GitHub Actions from it.

## Uninstall

Tray > turn off **Start with Windows**, then tray > **Quit**. Delete `hush.exe`
and the `%APPDATA%\Hush` folder.

---

## Building from source

Needs Rust (https://rustup.rs). From the repo folder:

```
cargo build --release
```

The app is written in Rust using Microsoft's `windows` crate:
`UserNotificationListener` reads notifications, Direct2D and DirectWrite draw the
cards, the menu and the settings window, and a WinEvent hook hides Windows' banner.
