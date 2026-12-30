import { lazy, StrictMode, Suspense } from "react";
import { createRoot } from "react-dom/client";
import {
  applyChatTypographyCssVars,
  loadChatTypographyPrefs,
} from "@/shared/utils/chat-typography";
import { loadExtensions, syncEnabledCssStyles } from "@/shared/utils/userscripts";
import "./styles/inter-font.css";
import { App } from "./app";
import "./styles/globals.css";

const CallPipWindow = lazy(() =>
  import("@/features/call/components/call-pip-window").then((m) => ({
    default: m.CallPipWindow,
  })),
);

if (typeof document !== "undefined") {
  syncEnabledCssStyles(loadExtensions());
  applyChatTypographyCssVars(loadChatTypographyPrefs());
  const rootEl = document.documentElement;
  const setModality = (mode: "keyboard" | "pointer") => {
    rootEl.dataset.inputModality = mode;
  };
  setModality("pointer");

  window.addEventListener(
    "keydown",
    (e) => {
      if (
        e.key === "Meta" ||
        e.key === "OS" ||
        e.key === "Super" ||
        e.key === "Control" ||
        e.key === "Alt" ||
        e.key === "Shift"
      ) {
        return;
      }
      setModality("keyboard");
    },
    true,
  );
  for (const ev of ["pointerdown", "mousedown", "touchstart"] as const) {
    window.addEventListener(ev, () => setModality("pointer"), true);
  }
  window.addEventListener("blur", () => setModality("pointer"));
}

const isCallPipWindow =
  typeof window !== "undefined" &&
  new URLSearchParams(window.location.search).get("window") === "call-pip";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    {isCallPipWindow ? (
      <Suspense fallback={null}>
        <CallPipWindow />
      </Suspense>
    ) : (
      <App />
    )}
  </StrictMode>,
);
