# Installing Meow on Linux

About ten minutes, most of it waiting. Claude can do the installation for you, or you type a few commands yourself.

**You need**

- Ubuntu 24.04 or newer, on a 64-bit Intel or AMD computer. Other distributions may work, but have not been tried.
- Ubuntu's own desktop, GNOME. It works on **Wayland**, which Ubuntu starts with, and on X11. On another desktop, choose an X11 session.
- A paid Claude plan that includes Claude Code
- About 1 GB of free disk space, and another 1 GB if you want to talk to Meow

## 1. Install Meow

### The easy way: ask Claude

Open [Claude Code](https://code.claude.com/docs) and sign in. Paste this:

```text
Install Meow on this computer from https://github.com/kushagr1501/meow
Follow linux/INSTALL.md. Install anything that is missing, run the installer,
then help me try my first command.
```

Claude looks at what is missing, builds Meow and installs it. It asks before it runs commands. Type your password yourself if `sudo` asks for it. Never give it to Claude.

### By hand

Open a terminal. Paste each command and press <kbd>Enter</kbd>. Skip what you already have.

What Meow is built with, and what it uses to record the screen, copy screenshots and hear you:

```sh
sudo apt install git curl build-essential bzip2 ffmpeg xclip pulseaudio-utils
```

[Rust](https://rustup.rs). Press <kbd>Enter</kbd> when it asks how to proceed.

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Then Meow itself:

```sh
git clone https://github.com/kushagr1501/meow
cd meow
linux/install.sh --voice
```

Leave out `--voice` if you only want to type. It saves a download of about 690 MB, and you can run the line again with it later.

It ends with `Meow is in your app menu now.`

**Then log out and in once.** On Wayland, Meow has a small GNOME extension, which GNOME loads when you log in. It tells Meow which windows are open, brings them forward, and holds the shortcut and the bar. It does not see your screen or what you type. On X11 you can skip this.

## 2. Sign in to Claude

Meow uses the Claude Code on your computer and your own Claude plan. If you use Claude Code in a terminal already, skip this.

Install Claude Code:

```sh
curl -fsSL https://claude.ai/install.sh | bash
```

Open a new terminal and sign in:

```sh
claude auth login
```

Your browser opens to sign in. You can check it with `claude auth status`.

## 3. Meet the cat

Open **Meow** from your app menu. Then press <kbd>Alt</kbd> + <kbd>Space</kbd>, and the bar opens at the top of the screen.

<img src="pictures/1-bar.png" width="560" alt="The empty bar, with the cat on its left">

**Type** what you want and press <kbd>Enter</kbd>, or hold the shortcut and **talk**. Let go when you are done. The bar shows what it hears.

<img src="pictures/2-talk.png" width="560" alt="The bar while it listens, with the words it has heard so far">

While it works, the bar says what it is doing. <kbd>Esc</kbd> twice stops it at any time.

<img src="pictures/3-works.png" width="560" alt="The bar while it works, saying Searching YouTube">

If something can't be taken back, or your wish could mean several things, it asks first.

<img src="pictures/4-asks.png" width="560" alt="The bar asking whether to delete a folder for good, with the buttons Yes and No">

GNOME often keeps <kbd>Alt</kbd> + <kbd>Space</kbd> for itself. Meow then takes <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>Space</kbd> or <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>M</kbd>, and its menu shows which.

**Right-click the cat** for the menu: model, usage, screen recording, log and exit. Drag the cat to put the bar somewhere else.

### The first task on Wayland

Ubuntu asks once whether Meow may use your screen, in a window named **Remote Desktop**:

1. Click your screen, if it has no blue frame yet. With several, click each one Meow may use.
2. Switch on **Allow Remote Interaction**. Without it, Meow can't click or type.
3. Leave **Remember This Selection** ticked, and click **Share**.

While Meow uses the screen, an orange button shows in the top bar. Click it to stop Meow at once. It goes away by itself when Meow has had nothing to do for a while.

## Your first commands

- `open youtube and search for lofi beats`
- `take a screenshot`, then `open it`
- `scroll down`
- `which model`

To start Meow with your computer, right-click the cat and choose **Start when I log in**.

## If something does not work

| What you see | What to do |
| --- | --- |
| `On Wayland I need my GNOME extension` | Log out and in once. If it stays, run `linux/install.sh` again, and look whether **Meow** is switched on in the Extensions app. |
| `I may not use the screen yet` | Ask again, and answer the window as [above](#the-first-task-on-wayland). |
| The shortcut does nothing on Wayland | The same as for the extension. |
| <kbd>Alt</kbd> + <kbd>Space</kbd> opens a window menu | Try <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>Space</kbd>. |
| `Claude Code is not installed` or `not signed in` | Do [part 2](#2-sign-in-to-claude). |
| `The voice files are missing` | Run `linux/install.sh --voice`. |
| Meow does not hear you | `sudo apt install pulseaudio-utils`, and check the microphone in your sound settings. |
| `linker cc not found` | `sudo apt install build-essential` |
| Screen recording needs ffmpeg | `sudo apt install ffmpeg` |
| Anything else | Right-click the cat and choose **Open log**. The last lines say what happened. |

The Linux version is newer than the Windows one, so expect a rough edge or two. On Wayland it was tested with GNOME 46, which Ubuntu 24.04 has. Newer versions of GNOME should work, but have not been tried.

## Updating

In the `meow` folder you cloned:

```sh
git pull
linux/install.sh
```

Then open Meow from the app menu. The new one takes over from the old one. If the installer asks you to log out and in, do that first.

Your settings and the voice files are kept.

## Removing Meow

1. Right-click the cat. If **Start when I log in** is ticked, choose it to turn it off. Then choose **Exit Meow**.
2. Delete its files. The first folder holds the program, the settings, the log and the voice files.

   ```sh
   rm -r ~/.local/share/meow
   rm ~/.local/bin/meow ~/.local/share/applications/meow.desktop
   gnome-extensions disable meow@kushagr1501.github.io
   rm -r ~/.local/share/gnome-shell/extensions/meow@kushagr1501.github.io
   ```

Your screenshots and recordings stay where they are.

## Notes for Claude

If you are installing Meow for someone:

- Check first what is there: `echo $XDG_SESSION_TYPE $XDG_CURRENT_DESKTOP` (on `wayland` the desktop has to be GNOME), `cargo --version` or `~/.cargo/bin/cargo --version`, and `claude auth status`. Without a terminal to answer in, install Rust with `sh -s -- -y` in place of `sh`.
- `linux/install.sh` builds and installs Meow, without root. It does not open it. On Wayland, logging out ends your session as well, so ask the user to do it last.
- The window that asks for the screen is the user's to answer.
- Ask whether they want to talk to Meow before you use `--voice`: it downloads about 690 MB.
- `sudo` and signing in to Claude are the user's to do.
- The log is `~/.local/share/meow/data/meow.log`. `~/.local/bin/meow --exit` closes Meow.
