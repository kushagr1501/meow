# Installing Meow on a Mac

About ten minutes from start to finish, most of it waiting. Claude can do the installation for you, or you type a few commands yourself. After that, Meow shows you what to do.

**You need**

- macOS 14 or newer. Meow has been tried on a Mac with Apple silicon and macOS 26. Other Macs should work, but have not been tried.
- A paid Claude plan that includes Claude Code
- About 2 GB of free disk space, and another 1.5 GB if you want to talk to Meow

## 1. Install Meow

### The easy way: ask Claude

Open [Claude Code](https://code.claude.com/docs) and sign in. In the Claude desktop app it is the **Code** tab, so you need no Terminal. Paste this:

```text
Install Meow on this Mac from https://github.com/kushagr1501/meow
Follow macos/INSTALL.md. Install anything that is missing, run the installer,
then guide me through Meow's five setup steps one at a time.
```

Claude looks at what is missing, builds Meow and opens it. It asks before it runs commands. Three things are up to you:

- Press **Install** if a window about Apple's command line tools appears.
- Type your password yourself if macOS asks for it. Never give it to Claude.
- Turn on Meow's two permissions in [part 2](#2-follow-meows-five-steps). macOS lets only you do that.

### By hand

Open **Terminal** (press <kbd>Cmd</kbd> + <kbd>Space</kbd>, type `Terminal`, press <kbd>Return</kbd>). Paste each command and press <kbd>Return</kbd>. Skip what you already have.

Apple's command line tools. A window opens: press **Install** and wait until it is done.

```sh
xcode-select --install
```

[Rust](https://rustup.rs), which builds Meow. Press <kbd>Return</kbd> when it asks how to proceed.

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Then Meow itself:

```sh
git clone https://github.com/kushagr1501/meow
cd meow
macos/install.sh
```

The first time, this takes a minute or two. It ends with `Meow is in /Applications/Meow.app`, and Meow opens at the top of your screen.

## 2. Follow Meow's five steps

Meow shows one step at a time and ticks it off by itself. You can close the card at any time: click the cat in the menu bar and choose **Finish setting up Meow** to go on.

### Step 1: Sign in to Claude

<img src="pictures/1-claude.png" width="560" alt="Step 1 with the button Sign in">

If you use Claude Code already, this is ticked off at once. Otherwise press the button. A Terminal window installs Claude Code if it is missing, and opens your browser to sign in.

### Step 2: Let Meow click and type

<img src="pictures/2-click.png" width="560" alt="Step 2 with the button Open Settings">

1. Press **Open Settings**. The page **Accessibility** opens.
2. Turn on the switch next to **Meow**. macOS may ask for your password or Touch ID.

### Step 3: Let Meow see the screen

<img src="pictures/3-see.png" width="560" alt="Step 3, which asks to press the plus below the upper list">

The card looks like this once you have pressed **Open Settings**. It is the one step that is easy to get wrong: new versions of macOS don't list Meow here by themselves, so you add it.

1. Press **Open Settings**. The page **Screen & System Audio Recording** opens. It has two lists.
2. Press the small **+** right below the **upper** list. The lower one, *System Audio Recording Only*, is not enough.
3. Choose **Meow** in **Applications** and press **Open**.
4. Make sure that the switch next to Meow is on. If macOS offers **Quit & Reopen**, press it.

Meow closes for a moment, comes back by itself, and goes on with step 4.

### Step 4: Talk to Meow (optional)

<img src="pictures/4-talk.png" width="560" alt="Step 4 with the buttons Download and Skip">

Press **Download** to speak instead of typing. It fetches about 690 MB once, and you can go on meanwhile. Then press **Allow microphone**, and **Allow** in the message of macOS. Or press **Skip**: everything works by typing.

### Step 5: Try the shortcut

<img src="pictures/5-shortcut.png" width="560" alt="Step 5 with the buttons Other keys and Skip">

Press <kbd>Option</kbd> + <kbd>Space</kbd>. If another app opens instead, such as ChatGPT, press **Other keys** and try the new ones.

### Done

<img src="pictures/6-ready.png" width="560" alt="All steps ticked off, with the button Try it: open Calculator">

Press **Try it: open Calculator** to see Meow at work.

## Your first commands

Press <kbd>Option</kbd> + <kbd>Space</kbd>, type one of these and press <kbd>Return</kbd>. To talk, hold <kbd>Option</kbd> + <kbd>Space</kbd>, speak English, and let go.

- `open youtube and search for lofi beats`
- `take a screenshot`
- `scroll down`

<kbd>Esc</kbd> twice stops Meow, whatever it is doing.

Two extras, if you want them:

- **Recording the screen** needs ffmpeg. With [Homebrew](https://brew.sh): `brew install ffmpeg`
- **Starting with your Mac:** click the cat in the menu bar and choose **Start when I log in**.

## If something does not work

| What you see | What to do |
| --- | --- |
| The card is gone | Click the cat in the menu bar, then **Finish setting up Meow**. |
| No cat in the menu bar | Open **Meow** from Applications. |
| Step 2: Meow is not in the list | Press **+** below the list and choose Meow in Applications. |
| Step 3: Meow is not in the window that opens with the **+** | Press <kbd>Cmd</kbd> + <kbd>Shift</kbd> + <kbd>G</kbd>, paste `/Applications/Meow.app` and press <kbd>Return</kbd>. |
| Step 3 is not ticked off, although the switch is on | Turn the switch off and on again. If that does not help, choose Meow in the list, press **−**, and add it again with **+**. |
| <kbd>Option</kbd> + <kbd>Space</kbd> opens another app | Click the cat in the menu bar, choose **Set up Meow again**, and press **Other keys** in step 5. |
| Meow is missing from your screenshots | That is on purpose: it leaves itself out. |
| `Meow is built with Rust, which is not on this Mac` | Install Rust as in [By hand](#by-hand), then run `macos/install.sh` again. |
| Anything else | Click the cat in the menu bar and choose **Open log**. The last lines say what happened. |

You can also ask Claude: "Meow is stuck at step 3, help me", with a screenshot.

## Updating

In the `meow` folder:

```sh
git pull
macos/install.sh
```

macOS gives its permissions to one exact build of Meow, so after an update you do steps 2 and 3 again. The rest is kept.

## Removing Meow

1. Click the cat in the menu bar. If **Start when I log in** is ticked, choose it to turn it off. Then choose **Exit Meow**.
2. Take back its permissions, in Terminal:

   ```sh
   for p in Accessibility ScreenCapture Microphone; do tccutil reset $p io.github.kushagr1501.meow; done
   ```

3. Move **Meow** from Applications to the Trash.
4. In the Finder, press <kbd>Cmd</kbd> + <kbd>Shift</kbd> + <kbd>G</kbd>, paste `~/Library/Application Support` and press <kbd>Return</kbd>. Move the folder **Meow** to the Trash: it holds the settings, the log and the voice files.

Your screenshots and recordings stay in `Pictures` and `Movies`.

## Notes for Claude

If you are installing Meow for someone:

- Check first what is there: `xcode-select -p`, `cargo --version` or `~/.cargo/bin/cargo --version`, and `sw_vers` (macOS 14 or newer). Without a terminal to answer in, install Rust with `sh -s -- -y` in place of `sh`.
- `macos/install.sh` builds, installs and opens Meow. Run it once. Every new build loses the permissions, so don't run it again while the user is in the middle of the steps.
- The permissions are the user's to give. Explain the switch or the **+**, and wait.
- Meow leaves its own card out of screenshots. To see how far it is, read the lines with `setup:` in `~/Library/Application Support/Meow/data/meow.log`. Once the steps are finished, `meow.json` in the same folder has `"set_up":true`.
