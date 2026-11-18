# Home Manager

The flake has a Home Manager module, `programs.ond`. It installs Ond on Linux and writes the settings you give it to `managed.json`, next to Ond's own settings file. Ond applies those over whatever was set in the app, and Settings shows each one greyed out with "Set in your Nix config". Anything you leave out stays editable in the app.

```nix
{
  inputs.ond.url = "github:Solidsilver/ond";

  # in your Home Manager configuration
  imports = [ inputs.ond.homeModules.default ];

  programs.ond = {
    enable = true;
    settings = {
      server = "https://music.example.com";
      username = "me";
      theme = "dark";
      accent = "teal";
      alpha_rail = true;
      playback = {
        replay_gain = "album";
        quality = "auto";
        format = "aac";
        kbps = 256;
      };
    };
  };
}
```

On macOS, Ond comes as an app bundle, so the module installs nothing there (`package` is `null`). It still writes the settings, to `~/Library/Application Support/dev.solidsilver.ond/managed.json`. On Linux the file goes in `~/.config/ond/managed.json`. Nothing else ever writes it, so you can also write it by hand if you don't use Home Manager.

Take a setting out of your config and Ond goes back to what the user had picked in the app before. Ond reads the file when it starts, so restart it after `home-manager switch`.

## Settings

Names and values are the same as in Ond's own `settings.json`. Ond logs a warning for a setting it doesn't know or a value it can't read, and ignores that one setting.

### Account and sources

| Setting | Values |
|---|---|
| `sources` | List of configured sources, each with `kind` (`"subsonic"` or `"local"`), optional `id`, `name`, `color` (0–7), plus `server`/`username` (Subsonic) or `folders` (local paths) |
| `server` | Legacy shorthand: the Navidrome/OpenSubsonic server's address, like `"https://music.example.com"` |
| `username` | Legacy shorthand: your username on that server |

`server` and `username` continue to work as before (equivalent to one managed `"subsonic"` source) and fill in the sign-in form while locking those fields. The password isn't a setting: Ond asks for it once and keeps it in the system keyring. If you change the server or username, Ond asks you to sign in again. Settings › Sources shows a managed source locked: it can be given a colour, but not renamed or removed.

Ond learns each server's type from a successful ping; `sources` entries need no identity field in managed config. Learned `server_identity` metadata is saved on the source in `settings.json` (under `managed_sources` for managed entries), so its label and logo also work offline after restarting.

The current library `scope` is a personal preference, saved leniently in
`settings.json` as `{ "all": true, "only": [] }` (optionally narrowed by source
ids). It is not a managed key. `work_offline` applies to all networked sources;
local folder sources keep scanning and playing.


### Appearance

| Setting | Values | Default |
|---|---|---|
| `theme` | `"system"`, `"light"`, `"dark"` | `"system"` |
| `zoom` | How large the interface is drawn, in percent: `80`, `90`, `100`, `110`, `125`, `150`, `175` or `200` (other numbers round to the nearest) | `100` |
| `accent` | `"blue"`, `"teal"`, `"green"`, `"amber"`, `"red"`, `"rose"`, `"violet"`, `"graphite"`, or your own color as `{ custom = [ 245 197 24 ]; }` (red, green, blue) | `"blue"` |
| `adapt_colors` | Colors follow the album art | `false` |
| `backdrop` | Blurred artwork behind the Player and Mini | `false` |
| `waveform` | The track's waveform as the seek bar | `false` |
| `waveform_bars.rounded` | Rounded bar ends | `false` |
| `waveform_bars.width` | Bar thickness in half points, 2 to 8 | `4` |
| `waveform_bars.gap` | Space between bars in half points, 1 to 6 | `2` |
| `alpha_rail` | The alphabet rail beside lists sorted by name | `false` |
| `artist_photos` | Artists' photos from the server | `true` |
| `combine_copies` | Combine matching albums and songs across sources | `false` |
| `prefer_copy` | Preferred reachable copy: `"source-order"` or `"best-quality"` | `"source-order"` |
| `window.system_title_bar` | Linux: the desktop's title bar instead of Ond's own buttons | `false` |

### Playback

| Setting | Values | Default |
|---|---|---|
| `scrobble` | Report plays to the server | `true` |
| `playback.replay_gain` | `"off"`, `"track"`, `"album"`, `"auto"` | `"off"` |
| `playback.preamp_db` | Pre-amp in dB, −12 to 12 | `0.0` |
| `playback.untagged_db` | Gain for tracks without ReplayGain tags, in dB, −12 to 0 | `-6.0` |
| `playback.quality` | `"original"`, `"auto"` (original at home, transcoded elsewhere), `"transcode"` | `"original"` |
| `playback.format` | `"aac"`, `"mp3"`, `"opus"` | `"aac"` |
| `playback.kbps` | `128`, `192`, `256`, `320` | `256` |

### Queue

| Setting | Values | Default |
|---|---|---|
| `queue.play_next` | `"top"` (the top of the queue), `"after-next"` (after earlier play-nexts) | `"top"` |
| `queue.add` | `"end"` (the end of the queue), `"before-source"` (after what you added, before the album or playlist) | `"end"` |
| `queue.on_play` | What playing something new does with what you added: `"keep-after"`, `"keep-before"`, `"clear"`, `"ask"` | `"keep-after"` |
| `queue.clear` | What Clear removes: `"everything"`, `"added"` (only what you added) | `"everything"` |

The presets in Settings › Queue set all four: Apple Music is `top`, `end`, `ask`, `everything`; Spotify is `after-next`, `before-source`, `keep-before`, `added`.

### Output

| Setting | Values | Default |
|---|---|---|
| `output_device` | A device ID to play through; leave it out to follow the system default | |
| `device_modes.<device ID>` | `"normal"` or `"bit-perfect"` for that device | `"normal"` |
| `device_volume_green` | In bit-perfect mode, a green dot in the volume slider's knob while it sets the device's own volume | `true` |
| `device_volume_db` | When the device's own volume shows in dB beside the slider: `"adjusting"`, `"always"`, `"never"` | `"adjusting"` |
| `device_hidden` | Device IDs left out of the output menu, e.g. `["BlackHole2ch_UID"]` | `[]` |
| `device_groups.<device ID>` | A group name for that device in the output menu | Hardware first, then "Other" for software devices |
| `device_change_toast` | Show a notice naming the output whenever playback moves to another device | `false` |
| `output_match_rate` | `true` switches the device to each song's sample rate in normal mode; `false` leaves it as the system has it (macOS only) | `false` |

Device IDs come from the system (CoreAudio's device UID on macOS; on Linux `alsa:<card id>:<device>`, like `alsa:DX3:0`, where the card id is the one in `/proc/asound/cards`) and aren't shown in the app. To find one, pick the device, or its mode in Settings › Output, in Ond once, then look in `settings.json` under `output_device` or `device_modes`.

### Offline and library

| Setting | Values | Default |
|---|---|---|
| `offline_dir` | The folder for downloads | Next to the library |
| `offline_limit_gb` | Cap on downloads in GB; leave it out for no limit | |
| `work_offline` | Don't connect; show only music that plays offline | `false` |
| `offline_unplayable` | Offline, a song that isn't downloaded: `"skip"` to the next one that is, or `"pause"` | `"skip"` |
| `stream_cache_mb` | Cap on the streaming cache in MB | `2048` |
| `analyze_playing` | Analyze each track as it plays | `false` |

Like a folder picked in Settings, `offline_dir` gets a folder of Ond's own inside it, `Ond Offline`, because Ond deletes files it doesn't recognize in its downloads folder. When you change it, Ond moves the existing downloads there the next time it starts.

### Experimental

| Setting | Values | Default |
|---|---|---|
| `experimental.spectrum` | Live spectrum in the now-playing display and the Player | `false` |
| `experimental.spectrogram` | Spectrogram in the Info tab | `false` |
| `experimental.visualizer` | The visualizer (⌘T) | `false` |
| `experimental.visualizer_pick` | `"flow"`, `"particles"`, `"ribbons"`, `"shuffle"` | `"flow"` |

Experimental settings may change or go away between versions.

### About

| Setting | Values | Default |
|---|---|---|
| `updates` | `"notify"`: look once a day for a newer release and say when there is one; `"install"`: also download a signed update and install on quit; `"off"`. Only copies from the GitHub releases look: one Nix installed never does | `"notify"` |
| `update_channel` | `"releases"`: full releases only; `"betas"`: includes prereleases. `null` follows the build: Betas for a prerelease, Releases otherwise. Switching uses the last check's cached results | `null` |
| `diagnostics_bar` | The diagnostics bar along the bottom | `false` |

The rest of `settings.json` is state the app keeps for itself (window positions, volume, column widths, whether the queue is open, grid or list views), and Ond ignores it in `managed.json`.

## Rede

Rede does not yet read managed settings. Its own `settings.json` has
`playback.skip_back` (15 seconds), `playback.skip_forward` (30 seconds),
`playback.speed` (1.0), and `playback.rewind` (5 seconds after more than five
minutes paused; 0 disables it). These are editable in the player's speed menu.

Rede also keeps `downloads.remove_when_finished` (false) and `downloads.limit`
(null for unlimited, otherwise bytes) in its own settings. Settings › Downloads
changes both.

Rede remembers `shown_library` on each account (`null` for All libraries,
otherwise the library id). This is a view preference, not a managed key;
missing book libraries read as All without changing the saved choice.
