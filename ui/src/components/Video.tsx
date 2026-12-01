// Camera video on the Fly page. Three sources, chosen by URL:
//  - WebRTC (WHEP) — lowest latency. Point MediaMTX (or go2rtc) at the camera's
//    RTSP/UDP stream and use http://<host>:8889/<path>/whep
//  - MJPEG — any http://…/stream.mjpg (many IP cameras, Raspberry Pi tools)
//  - Web page — anything else in an iframe (e.g. MediaMTX's HLS page http://<host>:8888/<path>)
import { useEffect, useRef, useState } from "preact/hooks";
import { signal } from "@preact/signals";

export const videoUrl = signal(localStorage.getItem("itads.video") ?? "");
export const videoOpen = signal(localStorage.getItem("itads.videoOpen") === "1");

type Kind = "whep" | "mjpeg" | "page";
export function kindOf(url: string): Kind {
  const u = url.toLowerCase();
  if (u.includes("/whep") || u.startsWith("whep:")) return "whep";
  if (/\.(mjpe?g|cgi)(\?|$)/.test(u) || u.includes("mjpeg") || u.includes("action=stream")) return "mjpeg";
  return "page";
}

export function VideoPanel({ big, onToggleBig }: { big: boolean; onToggleBig: () => void }) {
  const [edit, setEdit] = useState(!videoUrl.value);
  const [draft, setDraft] = useState(videoUrl.value);
  const url = videoUrl.value;
  const kind = kindOf(url);
  return (
    <div
      class="panel"
      style={
        big
          ? { position: "absolute", inset: "0", zIndex: 600, padding: 0, borderRadius: 0, background: "#000" }
          : { position: "absolute", right: "10px", bottom: "26px", width: "400px", zIndex: 600, padding: "4px", background: "#000" }
      }
    >
      <div class="row" style={{ position: "absolute", top: "6px", right: "6px", zIndex: 2, gap: "4px" }}>
        <button class="small" onClick={() => setEdit(!edit)}>⚙</button>
        <button class="small" onClick={onToggleBig}>{big ? "⤡" : "⤢"}</button>
        <button
          class="small"
          onClick={() => {
            videoOpen.value = false;
            localStorage.setItem("itads.videoOpen", "0");
          }}
        >
          ✕
        </button>
      </div>
      {edit ? (
        <div class="col" style={{ padding: "10px", background: "var(--panel)" }}>
          <b>Video source</b>
          <input placeholder="http://192.168.1.10:8889/cam/whep" value={draft} onInput={(e) => setDraft((e.target as HTMLInputElement).value)} />
          <div class="muted" style={{ fontSize: "11px" }}>
            WebRTC: a WHEP URL (MediaMTX: <span class="mono">http://host:8889/path/whep</span>). MJPEG: <span class="mono">…/stream.mjpg</span>. Anything else opens as a web page.
          </div>
          <div class="row">
            <button
              class="primary small"
              onClick={() => {
                videoUrl.value = draft.trim();
                localStorage.setItem("itads.video", videoUrl.value);
                setEdit(false);
              }}
            >
              Connect
            </button>
            <span class="muted">detected: {draft ? kindOf(draft) : "—"}</span>
          </div>
        </div>
      ) : kind === "whep" ? (
        <Whep url={url} big={big} />
      ) : kind === "mjpeg" ? (
        <img src={url} style={{ width: "100%", height: big ? "100%" : "auto", objectFit: "contain", display: "block" }} />
      ) : (
        <iframe src={url} style={{ width: "100%", height: big ? "100%" : "225px", border: 0, display: "block" }} allow="autoplay" />
      )}
    </div>
  );
}

function Whep({ url, big }: { url: string; big: boolean }) {
  const ref = useRef<HTMLVideoElement>(null);
  const [state, setState] = useState("connecting…");
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    let pc: RTCPeerConnection | null = new RTCPeerConnection();
    let resource: string | null = null;
    let closed = false;
    pc.addTransceiver("video", { direction: "recvonly" });
    pc.addTransceiver("audio", { direction: "recvonly" });
    pc.ontrack = (e) => {
      if (ref.current && e.streams[0]) ref.current.srcObject = e.streams[0];
    };
    pc.onconnectionstatechange = () => {
      const s = pc?.connectionState ?? "closed";
      setState(s === "connected" ? "" : s);
      if ((s === "failed" || s === "disconnected") && !closed) setTimeout(() => setRetry((n) => n + 1), 2000);
    };
    (async () => {
      try {
        const offer = await pc!.createOffer();
        await pc!.setLocalDescription(offer);
        await new Promise<void>((res) => {
          if (pc!.iceGatheringState === "complete") return res();
          const t = setTimeout(res, 1500);
          pc!.onicegatheringstatechange = () => pc!.iceGatheringState === "complete" && (clearTimeout(t), res());
        });
        const r = await fetch(url, { method: "POST", headers: { "Content-Type": "application/sdp" }, body: pc!.localDescription!.sdp });
        if (!r.ok) throw new Error(`WHEP ${r.status}`);
        resource = r.headers.get("Location");
        await pc!.setRemoteDescription({ type: "answer", sdp: await r.text() });
      } catch (e: any) {
        setState(`error: ${e.message}`);
        if (!closed) setTimeout(() => setRetry((n) => n + 1), 3000);
      }
    })();
    return () => {
      closed = true;
      if (resource) fetch(new URL(resource, url), { method: "DELETE" }).catch(() => {});
      pc?.close();
      pc = null;
    };
  }, [url, retry]);
  return (
    <div style={{ position: "relative", height: big ? "100%" : undefined }}>
      <video ref={ref} autoplay muted playsInline style={{ width: "100%", height: big ? "100%" : "auto", display: "block", background: "#000" }} />
      {state && <div class="muted" style={{ position: "absolute", left: "8px", bottom: "6px", fontSize: "12px" }}>{state}</div>}
    </div>
  );
}
