# Kilogram on Linux

Kilogram is an unofficial messenger client that uses the Telegram API. This page is for people who install it; how it protects your data and where that protection ends is described in `SECURITY.md` of the [repository](https://github.com/Lordenko/Kilogram) (in Ukrainian).

Supported: Arch Linux, Wayland, kernel 6.12 or newer. Everything here was tried on Hyprland. On other desktops Kilogram works, but its window does not return to its workspace after a lock.

## Install

1. Download three files from the [release page](https://github.com/Lordenko/Kilogram/releases): the package `kilogram-…-x86_64.pkg.tar.zst`, its signature `….sig`, and the public key `kilogram.asc`.
2. Check the key: `gpg --show-keys --with-fingerprint kilogram.asc`. The fingerprint must match the one in `packaging/arch/kilogram.asc` of the repository.
3. Trust it once: `sudo pacman-key --add kilogram.asc`, then `sudo pacman-key --lsign-key <fingerprint>`.
4. Check the package: `pacman-key --verify kilogram-…-x86_64.pkg.tar.zst.sig`. It must say “Good signature” and name the same key. Do not skip this: for a file from your disk pacman checks a signature that lies next to it, but by default says nothing when there is none.
5. Install: `sudo pacman -U kilogram-…-x86_64.pkg.tar.zst`.

Update the same way. If Kilogram is running, close it and start it again after the update.

## The chip of your computer

When you create a vault, Kilogram can bind it to the TPM chip. Then a copy of your disk is useless without this very computer. The price: if the board dies, the chip is reset, or sometimes after a BIOS update, the local data is gone for good. Your chats stay on the Telegram servers; secret chats do not.

Kilogram can use the chip only if your user is in the `tss` group:

```
sudo gpasswd -a "$USER" tss
```

Log out and log in again before you create the vault: the choice cannot be changed later. Every program of a user in this group can talk to the chip.

## Lock together with the screen

Kilogram locks when your screen does, if it can see that:

- **Hyprland:** any lock screen is seen, nothing to set up.
- **KDE Plasma, GNOME:** they tell the system that the screen is locked, and Kilogram listens to that.
- **Sway and others with `swaylock`:** `swaylock` started directly tells nobody. Let the system start it:

  ```
  # ~/.config/sway/config
  exec swayidle -w lock 'swaylock -f' before-sleep 'loginctl lock-session'
  bindsym $mod+l exec loginctl lock-session
  ```

  Now the key asks the system to lock the session. Both `swaylock` and Kilogram obey.

Kilogram also locks before sleep and after a time without your actions. That time is on the “Security” screen.

## Panic

`kilogram --panic` locks at once and forgets everything in memory, even what stays there to receive calls. Bind it to a key, for example in Hyprland:

```
hl.bind("SUPER + SHIFT + End", hl.dsp.exec_cmd("kilogram --panic"))
```

If you turned on “Panic erases everything” on the “Security” screen, the same command erases the vault without asking. This works while Kilogram is unlocked, or locked but still waiting for calls and messages. Before the first unlock after a start, and after a full lock, Kilogram does not know this setting yet, so the command only locks.

## Remove

`sudo pacman -R kilogram` removes the program, not your data: that is the encrypted folder `~/.local/share/kilogram`.

To remove the data too, do it from Kilogram **before** you remove the package: unlock it, turn on “Panic erases everything” and run `kilogram --panic`. This frees the place in the chip as well. If you simply delete the folder, that place stays taken; the screen for a new vault will offer to free it when the chip has no room.
