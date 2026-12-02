use super::*;

pub(super) const READ: &str = r#"(() => {
  const audio = document.querySelector(".player audio") ?? document.querySelector("audio");
  const meta = navigator.mediaSession?.metadata;
  if (!audio || !meta || !audio.currentSrc) return "null";
  return JSON.stringify({
    title: meta.title,
    artist: meta.artist,
    album: meta.album || null,
    cover: meta.artwork?.[0]?.src ?? null,
    playing: !audio.paused && !audio.ended,
    loading: !audio.paused && !audio.ended && audio.readyState < 2,
    position: Number.isFinite(audio.currentTime) ? audio.currentTime : 0,
    length: Number.isFinite(audio.duration) && audio.duration > 0 ? audio.duration : (() => {
      try {
        const queue = JSON.parse(localStorage.getItem("soundscape:queue") ?? "null");
        const track = queue?.tracks?.[queue.order?.[queue.position]];
        return typeof track?.duration === "number" && track.duration > 0 ? track.duration : null;
      } catch {
        return null;
      }
    })(),
    hasNext: Boolean(document.querySelector('[data-player="next"]:not([disabled])')),
    hasPrevious: Boolean(document.querySelector('[data-player="previous"]')),
    shuffle: (() => {
      const button = document.querySelector('[data-player="shuffle"]');
      return button ? button.getAttribute("aria-pressed") === "true" : null;
    })(),
    repeat: document.querySelector('[data-player="repeat"]')?.dataset.repeat ?? null,
    volume: (() => {
      try {
        const saved = JSON.parse(localStorage.getItem("soundscape-volume") ?? "null");
        if (saved?.muted === true) return 0;
        if (typeof saved?.volume === "number" && Number.isFinite(saved.volume)) {
          return Math.min(1, Math.max(0, saved.volume));
        }
      } catch {}
      return audio.muted ? 0 : Math.cbrt(audio.volume);
    })(),
    upNext: (() => {
      try {
        const queue = JSON.parse(localStorage.getItem("soundscape:queue") ?? "null");
        const repeat = document.querySelector('[data-player="repeat"]')?.dataset.repeat;
        if (!queue || !Array.isArray(queue.order) || !Array.isArray(queue.tracks) || repeat === "one") return null;
        let at = queue.position + 1;
        if (at >= queue.order.length) at = repeat === "all" && queue.order.length > 1 ? 0 : -1;
        const track = at >= 0 ? queue.tracks[queue.order[at]] : null;
        return track && typeof track.title === "string" && typeof track.artist === "string"
          ? { title: track.title, artist: track.artist }
          : null;
      } catch {
        return null;
      }
    })(),
  });
})()"#;

pub fn parse(json: &str) -> Option<Preview> {
    serde_json::from_str::<Option<Preview>>(json)
        .ok()
        .flatten()
        .filter(|preview| !preview.title.trim().is_empty())
}

pub fn set_shuffle_script(on: bool) -> String {
    format!(
        "(() => {{ const b = document.querySelector('[data-player=\"shuffle\"]:not([disabled])'); if (b && (b.getAttribute('aria-pressed') === 'true') !== {on}) b.click(); }})()"
    )
}

pub fn set_repeat_script(mode: &str) -> Option<String> {
    if !matches!(mode, "off" | "all" | "one") {
        return None;
    }
    Some(format!(
        "(() => {{ const b = document.querySelector('[data-player=\"repeat\"]:not([disabled])'); if (!b) return; for (let i = 0; i < 3 && b.dataset.repeat !== \"{mode}\"; i++) b.click(); }})()"
    ))
}

pub fn set_volume(app: &AppHandle, volume: f64) {
    let volume = if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if !crate::native_link::set_volume(app, volume) {
        if let Some(window) = app.get_webview_window(MAIN) {
            let _ = window.eval(crate::native_link::volume_script(volume));
        }
    }
    poke();
}

pub fn set_shuffle(app: &AppHandle, on: bool) {
    if !crate::native_link::set_shuffle(app, on) {
        if let Some(window) = app.get_webview_window(MAIN) {
            let _ = window.eval(set_shuffle_script(on));
        }
    }
    poke();
}

pub fn set_repeat(app: &AppHandle, mode: &str) {
    if !crate::native_link::set_repeat(app, mode) {
        if let (Some(window), Some(js)) = (app.get_webview_window(MAIN), set_repeat_script(mode)) {
            let _ = window.eval(js);
        }
    }
    poke();
}

pub fn next_wait(preview: Option<&Preview>) -> Duration {
    if preview.is_some() {
        EVERY
    } else {
        IDLE
    }
}

pub fn script(action: &str, seconds: f64) -> Option<String> {
    let body = match action {
        "play" => "a.play()".to_string(),
        "pause" => "a.pause()".to_string(),
        "toggle" => "a.paused || a.ended ? a.play() : a.pause()".to_string(),
        "stop" => "a.pause(); a.currentTime = 0".to_string(),
        "seek" => format!("a.currentTime = Math.max(0, a.currentTime + {seconds})"),
        "position" => format!("a.currentTime = {}", seconds.max(0.0)),
        "next" | "previous" | "shuffle" | "repeat" => {
            return Some(format!(
                "document.querySelector('[data-player=\"{action}\"]:not([disabled])')?.click()"
            ))
        }
        _ => return None,
    };
    Some(format!(
        "(() => {{ const a = document.querySelector(\".player audio\") ?? document.querySelector(\"audio\"); if (a) {{ {body}; }} }})()"
    ))
}

pub async fn evaluate(app: &AppHandle, script: impl Into<String>) -> Option<String> {
    crate::page::evaluate(app, script.into()).await
}

pub(super) async fn read(app: &AppHandle) -> Option<Preview> {
    if let Some(preview) = crate::native_link::preview(app) {
        return Some(preview);
    }
    parse(&evaluate(app, READ).await?)
}
