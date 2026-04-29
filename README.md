# CS2 Audio Toggle

<img width="493" height="293" alt="{C2910AF4-2275-4A7B-81A2-891411243939}" src="https://github.com/user-attachments/assets/c3fc6f23-81cc-49b3-96a7-4ee7749b6129" />

CS2 Audio Toggle is a small Windows app from FPSHEAVEN that generates a Counter-Strike 2 audio-output toggle config.

The app finds your Windows audio endpoints, shows their CS2-compatible output IDs, lets you choose two devices, and saves an `audio_toggle.cfg` file to your Desktop.

## Download

Download the latest release `.exe` from the GitHub Releases page:

```text
CS2 Audio Toggle.exe
```

Run the app, generate your config, then move the saved `audio_toggle.cfg` file into your CS2 config folder.

## How To Use

1. Open `CS2 Audio Toggle.exe`.
2. Select the fake/silent device first.
3. Select the real audio output second.
4. Click the bind field and press the key you want to use.
5. Click `Save .cfg`.
6. Move `audio_toggle.cfg` from your Desktop to:

```text
common\Counter-Strike Global Offensive\game\csgo\cfg
```

7. Launch CS2 and run:

```cfg
exec audio_toggle
```

After that, pressing your chosen bind toggles between the fake/silent output and your real audio output.

## Generated Config

The app creates a config like this:

```cfg
unbind "i";
alias "audio_fake" "sound_device_override {fake_output_id}; alias audio_swap audio_real";
alias "audio_real" "sound_device_override {real_output_id}; alias audio_swap audio_fake";
alias "audio_swap" "audio_fake";
bind "i" "audio_swap";
```

The first selected device is used as `audio_fake`. The second selected device is used as `audio_real`.

## Notes

- Windows only.
- Built for Counter-Strike 2.
- The app does not change your Windows audio settings.
- The app does not automatically install files into your CS2 folder.
- If Windows SmartScreen appears, that can happen with new unsigned apps.

