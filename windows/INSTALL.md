# Installing Meow on Windows

About ten minutes if Rust is there already, longer if it is not. Claude can do the installation for you, or you type a few commands yourself.

**You need**

- Windows 11
- A paid Claude plan that includes Claude Code
- About 1 GB of free disk space, and another 1 GB if you want to talk to Meow. Rust and Microsoft's build tools take several GB more if you don't have them.

## 1. Install Meow

### The easy way: ask Claude

Open [Claude Code](https://code.claude.com/docs) and sign in. In the Claude desktop app it is the **Code** tab, so you need no PowerShell. Paste this:

```text
Install Meow on this computer from https://github.com/kushagr1501/meow
Follow windows/INSTALL.md. Install anything that is missing, run the installer,
then help me try my first command.
```

Claude looks at what is missing, builds Meow and installs it. It asks before it runs commands. If Windows asks whether an installer may make changes, that is yours to answer.

### By hand

Open **PowerShell** from the Start menu. Paste each command and press <kbd>Enter</kbd>. Skip what you already have.

[Git](https://git-scm.com/downloads/win), which fetches Meow:

```powershell
winget install --id Git.Git -e
```

[Rust](https://rustup.rs), which builds it. If it says that the Visual Studio C++ build tools are missing, choose the quick install that it offers.

```powershell
winget install --id Rustlang.Rustup -e
```

Close PowerShell and open it again, so that it finds both. Then Meow itself:

```powershell
git clone https://github.com/kushagr1501/meow
cd meow
powershell -ExecutionPolicy Bypass -File windows\install.ps1 -Voice
```

Leave out `-Voice` if you only want to type. It saves a download of about 690 MB, and you can run the line again with it later.

It ends with `Meow is in C:\Users\you\Meow`, and Meow opens.

## 2. Sign in to Claude

Meow uses the Claude Code on your computer and your own Claude plan. If you use Claude Code in a terminal already, skip this.

Install Claude Code, in PowerShell:

```powershell
irm https://claude.ai/install.ps1 | iex
```

Open a new PowerShell and sign in:

```powershell
claude auth login
```

Your browser opens to sign in. You can check it with `claude auth status`.

## 3. Meet the cat

Press <kbd>Alt</kbd> + <kbd>Space</kbd>. The bar opens at the top of the screen.

<img src="pictures/1-bar.png" width="560" alt="The empty bar, with the cat on its left">

**Type** what you want and press <kbd>Enter</kbd>, or hold the shortcut and **talk**. Let go when you are done. The bar shows what it hears.

<img src="pictures/2-talk.png" width="560" alt="The bar while it listens, with the words it has heard so far">

While it works, the bar says what it is doing. <kbd>Esc</kbd> twice stops it at any time.

<img src="pictures/3-works.png" width="560" alt="The bar while it works, saying Searching YouTube">

If something can't be taken back, or your wish could mean several things, it asks first.

<img src="pictures/4-asks.png" width="560" alt="The bar asking whether to delete a folder for good, with the buttons Yes and No">

If another app has <kbd>Alt</kbd> + <kbd>Space</kbd>, Meow takes <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>Space</kbd> or <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>M</kbd>. The menu shows which.

**Right-click the cat**, in the bar or next to the clock, for the menu: model, usage, screen recording, log and exit. Drag the cat to put the bar somewhere else.

## Your first commands

- `open youtube and search for lofi beats`
- `take a screenshot`, then `open it`
- `scroll down`
- `which model`

Two extras, if you want them:

- **Recording the screen** needs ffmpeg: `winget install --id Gyan.FFmpeg -e`, then exit Meow and open it again.
- **Starting with Windows:** right-click the cat and choose **Start with Windows**.

## If something does not work

| What you see | What to do |
| --- | --- |
| No cat next to the clock | It may be behind the small arrow there. Otherwise open **Meow** from the Start menu. |
| <kbd>Alt</kbd> + <kbd>Space</kbd> opens something else | Right-click the cat: the menu shows the shortcut that Meow has. |
| `Claude Code is not installed` or `not signed in` | Do [part 2](#2-sign-in-to-claude). |
| `The voice files are missing` | Run the installer again with `-Voice`. |
| No sound is coming from your microphone | Check **Settings > Privacy & security > Microphone**, and the microphone key of your laptop. |
| `Meow is built with Rust, which is not on this computer` | Install Rust as in [By hand](#by-hand), open a new PowerShell and run the installer again. |
| `linker link.exe not found` | Microsoft's build tools are missing. Run `rustup-init` from [rustup.rs](https://rustup.rs), which offers them. |
| Nothing happens in one program | It may run as administrator. Windows does not let Meow click there. |
| Anything else | Right-click the cat and choose **Open log**. The last lines say what happened. |

## Updating

In the `meow` folder you cloned:

```powershell
git pull
powershell -ExecutionPolicy Bypass -File windows\install.ps1
```

Your settings and the voice files are kept.

## Removing Meow

1. Right-click the cat. If **Start with Windows** is ticked, choose it to turn it off. Then choose **Exit Meow**.
2. Delete the folder `Meow` in your user folder. It holds the program, the settings, the log and the voice files.
3. In the Start menu, right-click **Meow**, choose **Open file location** and delete the shortcut.

Your screenshots and recordings stay where they are.

## Notes for Claude

If you are installing Meow for someone:

- Check first what is there: `git --version`, `cargo --version` or `~\.cargo\bin\cargo --version`, and `claude auth status`. Rust needs the Visual Studio C++ build tools.
- `windows\install.ps1` builds, installs and opens Meow. It ends a running Meow from the same folder by itself.
- Ask whether they want to talk to Meow before you use `-Voice`: it downloads about 690 MB.
- Signing in to Claude is the user's to do.
- The log is `~\Meow\data\meow.log`. `~\Meow\meow.exe --exit` closes Meow.
