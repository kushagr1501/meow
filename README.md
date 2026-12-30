# Meow

A pixel cat that operates your computer. Say or type what you want, and it opens the app, finds the page, clicks, types, takes the screenshot, or gets the code written.

![Meow opening a video search, taking a screenshot and opening it, all by voice](website/meow-launch.gif)

<sub>The film is an animation of how Meow works, not a screen capture.</sub>

Meow runs on Windows 11, on Ubuntu Linux, and on macOS 14 or newer. It is one Rust program of about 1.5 MB on Windows, and it uses the [Claude Code](https://code.claude.com/docs) installation you already have. Speech is turned into text on your own computer.

## What you can say

| You say | Meow does |
| --- | --- |
| "open YouTube and search for lofi beats" | Opens the results page |
| "take a screenshot", then "open it" | Saves the picture, then opens it |
| "save the top 5 images" | Saves them from the page in front of you |
| "scroll down" | Scrolls, in about 0.15 s |
| "make me a snake game" | Has it written in the background and opens it |
| "show my usage" | Shows how many tokens Meow has used |

"It", "this" and "that one" work, and a search happens on the site you are on.

## Install

The easy way: open [Claude Code](https://code.claude.com/docs), sign in and paste this.

```text
Install Meow on this computer from https://github.com/kushagr1501/meow
Follow the INSTALL.md for my system, in the folder windows, linux or macos.
Install anything that is missing, run the installer, then guide me through the rest.
```

Or by hand, with [Rust](https://rustup.rs) and Claude Code, signed in with `claude auth login`. Each installer builds Meow and puts it in place. The guides go through everything with pictures, and help if something does not work.

### Windows

**[Installation guide for Windows](windows/INSTALL.md)**

```powershell
git clone https://github.com/kushagr1501/meow
cd meow
powershell -ExecutionPolicy Bypass -File windows\install.ps1 -Voice
```

### Linux

**[Installation guide for Linux](linux/INSTALL.md)**

Made for Ubuntu 24.04 or newer, on Wayland or X11. On Wayland it needs Ubuntu's own desktop, GNOME, and brings a small extension for it.

```sh
sudo apt install git curl build-essential bzip2 ffmpeg xclip pulseaudio-utils
git clone https://github.com/kushagr1501/meow
cd meow
linux/install.sh --voice
```

Then log out and in once, so that GNOME loads the extension.

On both systems, the voice option fetches the speech files, about 690 MB. Without them, everything works by typing.

### macOS

**[Installation guide for the Mac](macos/INSTALL.md)**

Needs macOS 14 or newer and Apple's command line tools (`xcode-select --install`).

```sh
git clone https://github.com/kushagr1501/meow
cd meow
macos/install.sh
```

Meow takes you through five steps, and ticks each one off by itself:

1. **Sign in to Claude.** If Claude Code is missing, Meow offers to install it.
2. **Let Meow click and type** (Accessibility)
3. **Let Meow see the screen** (Screen & System Audio Recording). Newer versions of macOS don't list Meow here by themselves: press **+** and choose it. Meow restarts once after this.
4. **Talk to Meow.** Optional: downloads the voice files (about 690 MB) and asks for the microphone.
5. **Try the shortcut.** If another app already uses <kbd>Option</kbd> + <kbd>Space</kbd>, pick other keys here.

You can close the steps at any time. They are in the menu of the cat in the menu bar.

macOS gives its permissions to one build of Meow. After an update it wants them again, and Meow shows only the steps that are missing.

To record the screen, Meow also needs ffmpeg: `brew install ffmpeg`.

## Use

| | |
| --- | --- |
| <kbd>Alt</kbd> + <kbd>Space</kbd> (<kbd>Option</kbd> + <kbd>Space</kbd> on a Mac) | Open the bar |
| Hold <kbd>Alt</kbd> + <kbd>Space</kbd> | Talk, and let go when you are done |
| <kbd>Esc</kbd> twice | Stop whatever Meow is doing |
| Right-click the cat (or click it in the menu bar of a Mac) | Model, usage, recording, log |
| Drag the cat | Put the bar somewhere else |

If another program has taken <kbd>Alt</kbd> + <kbd>Space</kbd>, Meow picks a different shortcut and shows it in the menu. On a Mac it can't always tell: apps such as ChatGPT use the same one, so choose other keys in the last of the first steps, or change them in that app.

## How it works

1. **Plain commands** such as scrolling, opening an app or taking a screenshot are recognised by Meow itself. No model is asked.
2. **Everything else** goes to Claude with a picture of the screen and the names of the controls in the front window. Claude answers with a list of steps, and Meow carries out each one while the rest is still being written.
3. **Coding** has two roles. Claude writes the instructions and reviews the result, for up to three rounds. DeepSeek writes the code.

Voice uses NVIDIA's Parakeet model through sherpa-onnx, in a separate process. It understands English.

<details>
<summary>Where things are in the source</summary>

| File | What it does |
| --- | --- |
| `src/agent.rs` | The loop: look, ask, act |
| `src/instant.rs` | Commands that need no model |
| `src/act.rs`, `src/screen.rs` | Clicking and typing, and reading the screen |
| `src/claude.rs`, `src/dsh.rs` | Talking to Claude Code and to DeepSeek Harness |
| `src/code.rs` | Coding jobs: copy, instruct, review, undo |
| `src/ear.rs`, `src/voice.rs`, `src/sound.rs` | Speech to text, and guessing misheard names |
| `src/bar.rs`, `src/cat.rs`, `src/draw.rs` | The bar and the cat |
| `src/os/` | What differs between Windows, Linux and macOS |
| `website/` | The website, and the page the film was made from |

</details>

### Coding

This part is optional. It needs [OpenCode Go](https://opencode.ai/docs/console/go/) and DeepSeek Harness, with your Go key saved in it. New projects go to `Documents/Meow Projects`. For an existing one, name its folder: "fix the login bug in my shop project". Say "coding status", "stop coding" or "undo coding" at any time.

It has been tested on Windows. On Linux and macOS it is untested.

## Before you run it

Meow operates your real computer, and it is built to act rather than ask.

- **It asks first** before deleting something for good or spending money. It does not ask before sending a message you told it to send.
- **Your screen is sent to the model** when a request needs one: to Anthropic, or to DeepSeek through OpenCode if you choose that model. Your voice never leaves the computer.
- **Password managers:** Meow does nothing while one is in front.
- **Coding jobs** can write only inside the project's folder, which DeepSeek Harness's sandbox enforces. They can still read other files and use the internet.
- **Data** such as the settings and the log stays in a `data` folder next to the program. On a Mac it is in `~/Library/Application Support/Meow`.

Meow starts the unmodified Claude Code program with your own login and never sees your credentials. What it does counts toward your plan. Read Anthropic's [terms on authentication](https://code.claude.com/docs/en/legal-and-compliance) before you build a product on this.

## Development

```sh
cargo test
cargo run
```

A debug build has its own window and its own data, so it can run beside an installed Meow.

## Credits

- [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) (Apache 2.0) and [ONNX Runtime](https://github.com/microsoft/onnxruntime) (MIT)
- [Parakeet TDT 0.6B v2](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v2) by NVIDIA (CC BY 4.0)
- Ideas for the quick commands from [Freefall](https://github.com/walidboulanouar/freefall) (MIT)

Meow is an independent project, not made or endorsed by Anthropic, DeepSeek, OpenCode or Microsoft.

## License

[MIT](LICENSE)
