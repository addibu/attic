import { t } from "./i18n";
import { createRoot } from "react-dom/client";
import "./style.css";
import { App } from "./App";
import { useLook } from "./Appearance";
import { PublicPage } from "./PublicPage";
import { useDoor } from "./route";
import { SignIn } from "./SignIn";
import { VisitorPage } from "./VisitorPage";
import { connect, refresh, useAttic } from "./store";

function Root() {
  const { phase } = useAttic();
  const [look, setLook] = useLook();
  const door = useDoor();
  if (door?.kind === "link") return <PublicPage key={door.token} token={door.token} />;
  if (door?.kind === "page") return <VisitorPage key={door.token} token={door.token} />;
  if (door) return <SignIn key={door.token} create invite={door.token} />;
  if (phase === "open") return <App look={look} setLook={setLook} />;
  if (phase === "signup" || phase === "login") return <SignIn key={phase} create={phase === "signup"} />;
  if (phase === "unreachable") return <main className="sign"><div><h1>{t("The server is not responding")}</h1><p className="muted">{t("Check that Attic is running on your machine.")}</p><button className="btn primary" onClick={connect}>{t("Try again")}</button></div></main>;
  return null;
}

connect();
// What changes from another device appears by itself. Without changes, the server answers in a few bytes.
const sync = () => { if (document.querySelector(".app") && !document.hidden) refresh().catch(() => {}); };
setInterval(sync, 10_000);
document.addEventListener("visibilitychange", sync);
createRoot(document.getElementById("root")!).render(<Root />);
