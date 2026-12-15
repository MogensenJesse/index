// A video with the kit's controls: click it or the button to play and pause, drag the bar to seek. Its first frame
// shows until it plays. The grid keeps the keyboard: the arrow keys move between photos, as they do for a photo.
import { useState, type CSSProperties } from "react";
import { previewUrl, type FileEntry } from "../api";
import { clock } from "../format";
import { GLYPH, Icon } from "../icons";

export const togglePlay = (v: HTMLVideoElement) => (v.paused ? void v.play() : v.pause());

export function Player({ file, onDoubleClick }: { file: FileEntry; onDoubleClick?: () => void }) {
  const [video, setVideo] = useState<HTMLVideoElement | null>(null);
  const [failed, setFailed] = useState(false);
  const [playing, setPlaying] = useState(false);
  const [time, setTime] = useState(0);
  const [length, setLength] = useState(file.duration ?? 0);
  const [muted, setMuted] = useState(false);
  if (failed) return <span className="none">Can't play this here. Enter opens it in its app.</span>;
  return (
    <div className={playing ? "player playing" : "player"} onFocus={() => document.querySelector<HTMLElement>(".content .grid")?.focus()}>
      <video
        ref={setVideo}
        src={previewUrl(file, "video")}
        poster={previewUrl(file, "large")}
        preload="metadata"
        onClick={(e) => togglePlay(e.currentTarget)}
        onDoubleClick={onDoubleClick}
        onPlay={() => setPlaying(true)}
        onPause={() => setPlaying(false)}
        onTimeUpdate={(e) => setTime(e.currentTarget.currentTime)}
        onLoadedMetadata={(e) => setLength(e.currentTarget.duration)}
        onVolumeChange={(e) => setMuted(e.currentTarget.muted)}
        onError={() => setFailed(true)}
      />
      <div className="player-bar">
        <button className="btn ghost icon" title={playing ? "Pause" : "Play"} disabled={!video} onClick={() => video && togglePlay(video)}>
          <Icon glyph={playing ? GLYPH.pause : GLYPH.play} />
        </button>
        <span className="time">
          {clock(time)} / {clock(length)}
        </span>
        <input
          className="slider"
          type="range"
          min={0}
          max={length || 1}
          step="any"
          value={time}
          aria-label="Position"
          style={{ "--fill": `${length ? (time / length) * 100 : 0}%` } as CSSProperties}
          onChange={(e) => video && (video.currentTime = +e.target.value)}
        />
        <button className="btn ghost icon" title={muted ? "Sound on" : "Sound off"} disabled={!video} onClick={() => video && (video.muted = !video.muted)}>
          <Icon glyph={muted ? GLYPH.muted : GLYPH.volume} />
        </button>
      </div>
    </div>
  );
}
