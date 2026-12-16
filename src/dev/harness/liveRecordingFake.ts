/**
 * Dublê do "Record live" (`commands/live_recording.rs`) para o harness.
 *
 * O atalho de verdade é do Windows (`RegisterHotKey`) e a leitura é do jogo; no
 * harness o F8 do próprio navegador faz o papel dos dois: armado, F8 começa e F8
 * para, e cada gravação devolve passos de mentira (um conjunto diferente por
 * vez, para ver "regravar" trocar a lista). O contador de passos sobe de 0,9 em
 * 0,9 s, como o PC conta enquanto a pessoa joga.
 */
type Emit = (event: string, payload: unknown) => void;

interface Status {
  available: boolean;
  armed: boolean;
  armedUntilMs: number | null;
  shortcut: string | null;
  userId: number | null;
  recording: boolean;
  recordingStartedAtMs: number | null;
  recordingSteps: number;
  result: null | {
    id: number;
    userId: number;
    steps: unknown[];
    droppedClicks: number;
    truncated: boolean;
    end: string;
    durationMs: number;
    sourceAspect: number | null;
  };
}

const TAKES: unknown[][] = [
  [
    { type: "key", key: "W", holdMs: 640 },
    { type: "wait", ms: 420 },
    { type: "key", key: "Space", holdMs: 80 },
    { type: "wait", ms: 900 },
    { type: "click", xPct: 48.5, yPct: 62.25 },
    { type: "wait", ms: 350 },
    { type: "key", key: "E", holdMs: 60 },
  ],
  [
    { type: "keyDown", key: "D" },
    { type: "wait", ms: 1500 },
    { type: "keyUp", key: "D" },
    { type: "wait", ms: 300 },
    { type: "key", key: "Space", holdMs: 70 },
  ],
];

let status: Status = idle();
let timer: ReturnType<typeof setInterval> | null = null;
let take = 0;
let wired = false;
let emitter: Emit = () => {};

function idle(): Status {
  return {
    available: true,
    armed: false,
    armedUntilMs: null,
    shortcut: null,
    userId: null,
    recording: false,
    recordingStartedAtMs: null,
    recordingSteps: 0,
    result: null,
  };
}

function publish(): void {
  emitter("live-recording", { ...status });
}

function stopTicker(): void {
  if (timer) clearInterval(timer);
  timer = null;
}

function start(): void {
  if (status.recording || !status.armed) return;
  const steps = TAKES[take % TAKES.length];
  status = { ...status, recording: true, recordingStartedAtMs: Date.now(), recordingSteps: 0 };
  publish();
  stopTicker();
  timer = setInterval(() => {
    if (!status.recording) return;
    status = { ...status, recordingSteps: Math.min(steps.length, status.recordingSteps + 1) };
    publish();
  }, 900);
}

function stop(): boolean {
  if (!status.recording) return false;
  stopTicker();
  const steps = TAKES[take % TAKES.length];
  const kept = Math.max(1, status.recordingSteps);
  take += 1;
  const id = (status.result?.id ?? 0) + 1;
  status = {
    ...status,
    recording: false,
    recordingStartedAtMs: null,
    recordingSteps: 0,
    armedUntilMs: Date.now() + 10 * 60 * 1000,
    result: {
      id,
      userId: status.userId ?? 0,
      steps: steps.slice(0, kept),
      droppedClicks: 0,
      truncated: false,
      end: "stopped",
      durationMs: 4000,
      sourceAspect: 1.7778,
    },
  };
  publish();
  return true;
}

function wire(): void {
  if (wired || typeof window === "undefined") return;
  wired = true;
  window.addEventListener("keydown", (e) => {
    if (e.code !== "F8" || !status.armed) return;
    e.preventDefault();
    if (status.recording) stop();
    else start();
  });
}

/** `undefined`: o comando não é deste dublê. */
export function liveRecordingFake(
  cmd: string,
  args: Record<string, unknown> | undefined,
  emit: Emit
): { value: unknown } | undefined {
  emitter = emit;
  switch (cmd) {
    case "get_live_recording_status":
      return { value: { ...status } };
    case "test_live_recording_shortcut":
      return { value: String(args?.shortcut ?? "F8") };
    case "arm_live_recording":
      wire();
      status = {
        ...status,
        armed: true,
        shortcut: String(args?.shortcut ?? "F8"),
        userId: Number(args?.userId ?? 0),
        armedUntilMs: Date.now() + 10 * 60 * 1000,
      };
      publish();
      return { value: { ...status } };
    case "cancel_live_recording":
      stopTicker();
      status = { ...status, armed: false, armedUntilMs: null, shortcut: null, recording: false, recordingStartedAtMs: null, recordingSteps: 0 };
      publish();
      return { value: { ...status } };
    case "start_live_recording":
      start();
      return { value: { ...status } };
    case "stop_live_recording":
      return { value: stop() };
    default:
      return undefined;
  }
}
