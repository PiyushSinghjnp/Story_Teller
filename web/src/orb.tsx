import { useEffect, useRef } from "react";
import { signal } from "./call";
export function Orb({ state }: { state: string }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const c = ref.current?.getContext("2d");
    if (!c) return;
    let id = 0,
      t = 0;
    const reduced = matchMedia("(prefers-reduced-motion:reduce)").matches;
    const draw = () => {
      if (!document.hidden) {
        const level = reduced ? 0 : Math.min(1, signal.level);
        signal.level *= 0.95;
        t +=
          state === "Preparing" ? 0.011 : state === "Listening" ? 0.033 : 0.021;
        c.clearRect(0, 0, 620, 620);
        c.save();
        c.translate(310, 310);
        c.globalCompositeOperation = "lighter";
        const color =
          (
            {
              Listening: "#44f9db",
              Narrating: "#ffac41",
              Answering: "#8ed9ff",
              Paused: "#838cc3",
              Interrupted: "#72abdc",
            } as Record<string, string>
          )[state] || "#fbbd71";
        const g = c.createRadialGradient(0, 0, 1, 0, 0, 300);
        g.addColorStop(0, "#6b78de42");
        g.addColorStop(0.54, color + "22");
        g.addColorStop(1, color + "00");
        c.fillStyle = g;
        c.fillRect(-310, -310, 620, 620);
        for (let k = 0; k < 76; k++) {
          const p = (k / 76) * Math.PI * 2;
          c.beginPath();
          for (let i = 0; i <= 168; i++) {
            const a = (i * Math.PI) / 84;
            const r =
              (183 +
                24 * Math.sin(a * 3 + t + p) +
                16 * Math.cos(5 * a - 2 * t + p * 0.999) +
                24 * Math.cos(p + 2 * a) +
                7 * Math.sin(t * 2)) *
              (1 + 0.12 * level);
            const x = r * Math.cos(a),
              y = r * Math.sin(a) * (1 - 0.27 * Math.sin(p + t) ** 2);
            c.lineTo(x, y);
          }
          c.strokeStyle =
            (k % 4 === 0 ? "#a8caff" : color) + (k % 7 === 0 ? "a3" : "51");
          c.lineWidth = k % 6 === 0 ? 1.65 : 0.85;
          c.stroke();
        }
        for (let i = 0; i < 160; i++) {
          const a = i * 2.399 + t * 0.2,
            r = 110 + 160 * Math.sin(i * 43.41) ** 2;
          c.fillStyle = color + "ac";
          c.fillRect(r * Math.sin(a), r * Math.cos(a), i % 3, i % 3);
        }
        c.restore();
      }
      if (!reduced && !["Paused", "Interrupted"].includes(state))
        id = window.setTimeout(draw, state === "Idle" ? 60 : 42);
    };
    draw();
    return () => clearTimeout(id);
  }, [state]);
  return <canvas aria-hidden ref={ref} width="620" height="620" />;
}
