use super::*;

pub fn volume_script(volume: f64) -> String {
    let volume = if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        DEFAULT_VOLUME
    };
    let stored = json!({ "volume": volume, "muted": false }).to_string();
    format!(
        "(() => {{ try {{ localStorage.setItem(\"soundscape-volume\", {}); window.dispatchEvent(new CustomEvent(\"soundscape-set-volume\", {{ detail: {volume} }})); }} catch {{}} }})()",
        Value::from(stored),
    )
}

pub fn page_script(id: &str, name: &str) -> String {
    format!(
        r#"(() => {{
  if (window.top !== window || window.soundscapeNative) return;
  window.soundscapeDeviceId = {};
  window.soundscapeDeviceName = {};
  window.soundscapeDeviceHeld = true;
  window.soundscapeNativeQueueSave = true;
  window.soundscapeNativeFullscreen = true;
  window.soundscapeNativeEq = true;
  const prefix = {};
  const saveVolume = (value) => {{
    if (typeof value !== "number" || !Number.isFinite(value) || value < 0 || value > 1) return;
    try {{
      localStorage.setItem("soundscape-volume", JSON.stringify({{ volume: value, muted: false }}));
      window.dispatchEvent(new CustomEvent("soundscape-set-volume", {{ detail: value }}));
    }} catch {{}}
  }};
  const settings = () => {{
    try {{
      const volume = JSON.parse(localStorage.getItem("soundscape-volume") ?? "null");
      const options = JSON.parse(localStorage.getItem("soundscape:player-options") ?? "null");
      const eq = options?.equalizer;
      return {{
        volume: typeof volume?.volume === "number" ? volume.volume : null,
        muted: volume?.muted === true,
        levelling: options?.levelling !== false,
        crossfade: typeof options?.crossfade === "number" ? options.crossfade : 0,
        visualizer: options?.visualizer !== false,
        visualizer_style: typeof options?.visualizerStyle === "string" ? options.visualizerStyle : "bars",
        visualizer_bounce: typeof options?.visualizerBounce === "string" ? options.visualizerBounce : "lively",
        visualizer_bars: [4, 6, 8, 12].includes(options?.visualizerBars) ? options.visualizerBars : 8,
        accent: typeof options?.accent === "string" ? options.accent : null,
        accent_icon: options?.accentIcon === true,
        theme: typeof options?.theme === "string" ? options.theme : null,
        equalizer: eq && typeof eq === "object"
          ? {{
              enabled: eq.enabled === true,
              bands: Array.isArray(eq.bands) ? eq.bands : [],
            }}
          : null,
      }};
    }} catch {{
      return null;
    }}
  }};
  const post = (message) => {{
    let sent = String(message);
    try {{
      const parsed = JSON.parse(sent);
      if (parsed?.do === "volume") saveVolume(parsed.volume);
      parsed.settings = settings();
      sent = JSON.stringify(parsed);
    }} catch {{}}
    if (window.ipc && typeof window.ipc.postMessage === "function") window.ipc.postMessage(prefix + sent);
    else console.log(prefix + sent);
  }};
  window.soundscapeNative = {{ postMessage: post }};
  window.dispatchEvent(new Event("soundscape-native-ready"));
  window.addEventListener("soundscape:player-options", () => post(JSON.stringify({{ do: "hello" }})));
}})();"#,
        Value::from(id),
        Value::from(name),
        Value::from(ASKED)
    )
}

pub fn script_for(app: &AppHandle) -> Option<String> {
    wanted(app).then(|| page_script(&device_id(app), &device_name()))
}

pub(super) fn track_json(track: &Track) -> Value {
    json!({
        "trackId": track.track_id,
        "title": track.title,
        "artist": track.artist,
        "album": track.album,
        "cover": track.cover,
        "songId": track.song_id,
    })
}

pub(super) fn sleep_json(sleep: Option<&SleepSnapshot>) -> Value {
    match sleep {
        Some(SleepSnapshot::AfterSong) => json!({ "kind": "song" }),
        Some(SleepSnapshot::Remaining(left)) => json!({ "kind": "time", "left": left.max(0.0) }),
        None => Value::Null,
    }
}

pub fn report_json(id: &str, name: &str, snapshot: Option<&Snapshot>, volume: f64) -> String {
    let state = match snapshot {
        Some(now) => json!({
            "track": track_json(&now.track),
            "playing": now.playing,
            "loading": now.playing && now.loading,
            "time": if now.time.is_finite() && now.time > 0.0 { now.time } else { 0.0 },
            "duration": now.duration.filter(|length| length.is_finite() && *length > 0.0),
            "volume": now.volume.clamp(0.0, 1.0),
            "blocked": false,
            "repeat": REPEAT_MODES.contains(&now.repeat.as_str()).then_some(now.repeat.as_str()),
            "shuffle": now.shuffle,
            "sleep": sleep_json(now.sleep.as_ref()),
            "transcoding": now.transcoding,
            "upNext": now
                .up_next
                .iter()
                .take(MOST_UP_NEXT)
                .map(|next| json!({ "trackId": next.track_id, "title": next.title, "artist": next.artist }))
                .collect::<Vec<_>>(),
        }),
        None => json!({
            "track": null,
            "playing": false,
            "loading": false,
            "time": 0,
            "duration": null,
            "volume": volume.clamp(0.0, 1.0),
            "blocked": false,
            "repeat": null,
            "shuffle": null,
            "sleep": null,
            "transcoding": null,
            "upNext": [],
        }),
    };
    json!({ "id": id, "name": name, "kind": KIND, "state": state }).to_string()
}

pub fn report_script(json: &str) -> String {
    format!(
        "(() => {{ const report = window.soundscapeNativeReport; if (report) report({json}); }})()"
    )
}

pub fn queue_saved_script(detail: &Value) -> String {
    format!(
        "window.dispatchEvent(new CustomEvent(\"soundscape-queue-saved\", {{ detail: {detail} }})), undefined"
    )
}

pub fn spectrum_script(bars: Option<&[f32]>) -> String {
    let detail = match bars {
        Some(bars) => Value::from(
            bars.iter()
                .map(|v| ((*v as f64) * 1000.0).round() / 1000.0)
                .collect::<Vec<_>>(),
        )
        .to_string(),
        None => "null".into(),
    };
    format!(
        "window.dispatchEvent(new CustomEvent(\"soundscape-spectrum\", {{ detail: {detail} }})), undefined"
    )
}
