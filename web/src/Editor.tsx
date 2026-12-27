import { t } from "./i18n";
import { useEffect, useRef, useState } from "react";
import { Users } from "lucide-react";
import { Draft, follow, type Op } from "./ot";
import * as store from "./store";
import type { Item } from "./types";
import { Modal } from "./ui";

/** An open text, which several people can write in at the same time. Everything saves itself. */
export function Editor({ item, onClose }: { item: Item; onClose: () => void }) {
  const area = useRef<HTMLTextAreaElement>(null);
  const draft = useRef<Draft | null>(null);
  const [ready, setReady] = useState(false);
  const [people, setPeople] = useState<string[]>([]);
  const [saved, setSaved] = useState(true);
  const [problem, setProblem] = useState("");
  /** Nothing can be written any more: permission removed, file deleted or error. */
  const [stopped, setStopped] = useState("");
  /** The person tried to close before everything had been sent. */
  const [leaving, setLeaving] = useState(false);
  const push = useRef(() => {});

  useEffect(() => {
    let over = false, desk: store.Desk, stream: EventSource | null = null, number = 0, kept = 0;
    const d = () => draft.current!;
    const status = () => setSaved(d().clean && kept >= d().rev);
    /** Shows a change from elsewhere without disturbing the cursor. */
    const show = (op: Op) => {
      const a = area.current;
      if (!a) return;
      const at = [follow(a.selectionStart, op), follow(a.selectionEnd, op)], top = a.scrollTop;
      a.value = d().text;
      a.setSelectionRange(at[0], at[1]);
      a.scrollTop = top;
    };
    const stop = (text: string) => { if (over) return; stream?.close(); setStopped(text); };
    const send = async () => {
      const op = d().next();
      status();
      if (!op) return;
      const body = { session: desk.session, seat: desk.seat, rev: d().rev, number: ++number, op };
      const mine = desk;
      try {
        for (;;) {
          const r = await store.sendText(item.id, body);
          if (over || mine !== desk || r === "ok") return;
          if (r === "reopen") return void open();
          await new Promise((ok) => setTimeout(ok, 1500));
          if (over || mine !== desk) return;
        }
      } catch (e) { stop((e as Error).message); }
    };
    push.current = send;
    const open = async (): Promise<void> => {
      stream?.close();
      let got: store.Desk;
      try { got = await store.openText(item.id); }
      catch (e) {
        // Server unreachable while working: what is written stays on screen, and we try again.
        if (!draft.current || store.answered(e)) return stop((e as Error).message);
        await new Promise((ok) => setTimeout(ok, 2000));
        return over ? undefined : open();
      }
      if (over) return;
      desk = got; number = 0; kept = got.rev;
      if (draft.current) show(d().reopen(got.text, got.rev));
      else { draft.current = new Draft(got.text, got.rev); setReady(true); }
      stream = store.listenText(item.id, got, got.rev);
      const from = stream;
      from.addEventListener("change", (e) => {
        const m: { rev: number; mine: boolean; op: Op } = JSON.parse(e.data);
        if (m.rev !== d().rev + 1) return;
        if (m.mine) { d().accepted(m.rev); send(); } else show(d().receive(m.op, m.rev));
        status();
      });
      from.addEventListener("status", (e) => {
        const m: { people: string[]; saved: number; problem: string | null } = JSON.parse(e.data);
        setPeople(m.people); setProblem(m.problem ?? ""); kept = m.saved; status();
      });
      from.addEventListener("closed", () => { open(); });
      from.addEventListener("gone", () => stop(t("This file was deleted, or is no longer shared with you.")));
      // The browser reconnects by itself after an interruption; it gives up if the server has closed this text.
      from.onerror = () => { if (from.readyState === EventSource.CLOSED && from === stream && !over) setTimeout(() => { if (!over && from === stream) open(); }, 1500); };
      send();
    };
    open();
    const warn = (e: BeforeUnloadEvent) => { if (draft.current && !draft.current.clean) e.preventDefault(); };
    addEventListener("beforeunload", warn);
    return () => { over = true; stream?.close(); draft.current = null; removeEventListener("beforeunload", warn); store.refresh().catch(() => {}); };
  }, [item.id]);
  useEffect(() => { if (ready && area.current) { area.current.value = draft.current!.text; area.current.focus(); area.current.setSelectionRange(0, 0); } }, [ready]);
  // The last upload arrived while we were waiting.
  useEffect(() => { if (leaving && draft.current?.clean) onClose(); }, [leaving, saved]); // eslint-disable-line react-hooks/exhaustive-deps

  const close = () => { if (!draft.current || draft.current.clean || leaving) onClose(); else setLeaving(true); };
  return (
    <Modal title={item.name} onClose={close} wide>
      <div className="editor">
        {ready ? <textarea ref={area} aria-label={t`Text of ${item.name}`} spellCheck={!/\.(csv|log|json|xml|ya?ml|toml|ini|html?|css|jsx?|tsx?|rs|py|sh)$/i.test(item.name)} readOnly={!!stopped}
          onChange={(e) => { draft.current!.text = e.target.value; setLeaving(false); push.current(); }} />
          : !stopped && <p className="muted">{t("Opening…")}</p>}
        {stopped && <p className="error" role="alert">{stopped}</p>}
        {problem && <p className="error" role="alert">{t`Not saved yet: ${problem}`}</p>}
        {leaving && !stopped && <p className="error" role="alert">{t("Your last words haven’t been sent yet. Closing now would lose them.")}</p>}
      </div>
      <footer>
        <span className="muted with" role="status">{!stopped && ready && <>{saved ? t("Saved") : t("Saving…")}
          {people.length > 0 && <><Users size={15} aria-hidden />{t`With ${[...new Set(people)].join(", ")}`}</>}</>}</span>
        <button className="btn primary" onClick={close}>{leaving && !stopped ? t("Close anyway") : t("Close")}</button></footer>
    </Modal>
  );
}
