# Hush

**Compact, rounded, customisable popups for Windows notifications.**
by Freddy Matthew R

Hush replaces Windows' plain notification banners with small pastel cards
anywhere on your screen, with a custom tray menu and a settings window with
live preview. Swipe cards away or swipe to reply, keep an eye on your music
with the **island** at the top of the screen, and find anything you missed in
**History**. It's a single ~1 MB app written in Rust, and it uses very little
memory. Notification Center still keeps Windows' own history too.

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

<a href="https://apps.microsoft.com/detail/9NKSR52M00F4"><img src="https://get.microsoft.com/images/en-us%20dark.svg" width="200" alt="Get Hush Popups from the Microsoft Store"></a>

**From the Microsoft Store:** [Hush Popups](https://apps.microsoft.com/detail/9NKSR52M00F4)
installs it and keeps it up to date for you.

**Or just one file:** download **[`hush.exe`](../../releases/latest/download/hush.exe)**
from the [latest release](../../releases/latest). That's it — no installer, nothing else to grab.
On an ARM PC (Snapdragon, Surface Pro X and the like), get
**[`hush-arm64.exe`](../../releases/latest/download/hush-arm64.exe)** instead: it runs natively, without emulation.
The Store picks the right one by itself.

Or install it with a command:

| | |
|---|---|
| **Scoop** | `scoop bucket add hush https://github.com/MxthThunder/scoop-hush` then `scoop install hush` |
| **winget** | `winget install MxthThunder.Hush` (once [the submission](https://github.com/microsoft/winget-pkgs/pull/515270) is approved) |

On first run Hush creates its data folder at **`%APPDATA%\Hush`**
(paste that into File Explorer's address bar to open it):

| Created automatically | What it is |
|---|---|
| `hush.toml` | Your settings, saved by the Customise window. |
| `skins\` | Your own skins. Comes with one example, "Lavender pill". |
| `hush.log` | Log of Hush's own events and errors (never notification text). |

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
| Swipe right | Closes the card (it shows **✕ Close** as you drag) |
| Swipe left | Reply (or Copy the code, or the notification's actions) |
| Copy 482913 | On cards with a one-time code (OTP), copies the code in one click |
| x / right-click / middle-click | Closes the card |
| Thin bar | Shows how much time the card has left |

### Keyboard shortcuts

| Keys | What happens |
|---|---|
| **Ctrl+Shift+Alt+X** | Close every card (they stay in Notification Center) |
| **Ctrl+Shift+Alt+R** | Start typing a reply to the newest chat card |
| **Ctrl+Shift+Alt+Q** | Pause or resume popups |
| **Ctrl+Shift+Alt+H** | Open History |
| **Ctrl+Shift+Alt+N** | Open the island (music controls), even if it had tucked away; press again to close |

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

## The island: music and calls

A small pill at the top of the screen shows what's playing in **Spotify,
Apple Music or Media Player** (browsers and other apps too, if you switch them
on): the cover, the song, and little bars that dance while it plays. The dark
notch takes on the colour of the album cover.

<p align="center">
  <img src="docs/island.png" width="420" alt="The island: a small pill with the song at the top of the screen, the open island with play controls, and an incoming call with Answer and Decline">
</p>

- **Rest the mouse on it** (or press **Ctrl+Shift+Alt+N**) to open it: bigger cover, artist, a progress bar
  (click to jump, scroll to nudge 10 s), **previous / play-pause / next**, and
  **shuffle / repeat** when the app offers them. Click the time to switch
  between length and time left; click the song to open the app.
- It stays out of your way: the small pill **lets clicks through** to whatever
  is under it until you rest the mouse on it, it **hides in full-screen** games,
  videos and presentations, it tucks away a few seconds after you pause, and
  **✕** hides it until the next song. Cards at the top move down below it.
- **Calls** from apps that ring through Windows notifications (Teams, Phone
  Link and others) open the island with the caller's photo and big **Answer**
  and **Decline** buttons. Hush presses the same buttons on the call's own
  notification. If it can't, Windows' own call banner comes back, so you can
  always answer.
- **WhatsApp calls** ring in WhatsApp's own small window, and the island picks
  those up too: its Answer and Decline press the buttons in that window.
  Discord works the same way when it shows a separate ringing window.
- Customise > Island turns it on or off, picks the apps, the corner (top left,
  centre or right), black notch or your skin's colours, and has **Sample song**
  and **Sample call** buttons to try it.

Hush only reads what Windows already shows in its media controls (the same
"now playing" box as the volume flyout). It never listens to audio or calls.

## History

Missed a card? Click the **clock** in the tray menu's header (or press
**Ctrl+Shift+Alt+H**) for your last 100 notifications, newest first, including
ones that arrived while Hush was paused or in Do not disturb. Click one to open
its app, or **Copy** its text. History lives **in memory only**: it's never
written to disk and is gone when Hush quits. Turn it off or clear it in
Customise > History.

<p align="center">
  <img src="docs/history.png" width="560" alt="Customise, History tab: recent notifications with their app, time and text">
</p>

## Do not disturb

When Windows' **Do not disturb** or a **Focus** session is on (or you're
presenting or in a full-screen game), Hush stays quiet too. Notifications still
go to Notification Center. The tray menu shows "Do not disturb" while
that's the case. Turn off **Customise > Behaviour > Follow Do not disturb** if
you want Hush cards anyway.

---

## The tray menu

Click the tray icon for a compact pastel menu:

- **On/off switch** in the header to pause popups, a **clock** for History and a **pin**
- **Your 3 favourite skins** (star them in Customise > Skins) and an **All skins** tile
- **Position picker**: a little desktop. Click one of the 9 spots, or drag the
  card there. Switch the chip to **Anywhere** to drop it on any spot you like
- A **Stay** slider
- Switches for **Hide Windows banners**, **Real app icons**, **Start with Windows** and the **Island**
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
| **Skins** | 10 built-in skins (Pastel, Bubblegum, Sky pill, Minimal, Midnight, Glass, Neon, Mint, Mono, Auto). Star up to 3 for the tray menu. **Save current look** makes your own skin |
| **Look** | Layout (Card, Pill, Minimal, Bubble), font, width, corners, text sizes, message lines, app badge, real app icons, sender photos, time bar, clock, shadow |
| **Colours** | Background (with opacity), border, text, secondary text, accent palette |
| **Motion** | Entrance animation (Slide, Pop, Fade, Bounce, Drop), which edge cards come in from, speed, how long cards stay (or until closed), cards at once, sound |
| **Apps** | Per app: its own colour, how long its cards stay, mute it |
| **Behaviour** | Position (9 spots, or anywhere), edge gap, gap between cards, what clicks do, swipe, hide Windows banners, start with Windows, Copy button for codes, keyboard shortcuts, update check |
| **Island** | Music and calls at the top of the screen: apps, corner, look, when it hides |
| **History** | Your recent notifications; keep history on or off, clear it |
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
- The island can't show a call timer: apps don't tell Windows when a call
  ends. Discord calls that ring only inside Discord's main window don't reach
  the island.
- If something goes wrong, press **Copy log** in Customise > About and paste it
  into a [bug report](../../issues/new/choose).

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
- Notification text is never written to disk. History is kept in memory only.
  `hush.log` only records Hush's own events and errors.
- The island reads only the song details Windows already shows in its media
  controls, and sends play / pause / skip like your keyboard's media keys.
- Full privacy policy: [PRIVACY.md](PRIVACY.md).
- Signing: the Store version is signed by Microsoft. `hush.exe` isn't signed yet,
  so SmartScreen may warn the first time; see [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md).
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
