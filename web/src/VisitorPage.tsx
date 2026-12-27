import { t } from "./i18n";
import { useEffect, useState } from "react";
import { Sandbox } from "./ExtensionFrame";
import type { Contribution } from "./extensions";
import { call } from "./store";
import { Logo } from "./ui";

interface Page { extension: string; name: string; contribution: Contribution; owner: string; data: unknown }

/** An extension's page opened to someone without an account. They can answer, nothing else. */
export function VisitorPage({ token }: { token: string }) {
  const [page, setPage] = useState<Page | null>(null);
  const [gone, setGone] = useState("");
  const url = `/api/pages/${token}`;
  useEffect(() => { call<Page>("GET", url).then(setPage, (e: Error) => setGone(e.message)); }, [url]);
  if (gone) return <main className="sign"><div><Logo /><h1>{t("Page unavailable")}</h1><p className="muted">{gone}</p></div></main>;
  if (!page) return null;
  return (
    <div className="public visitor">
      <header><Logo /><span className="muted">{t`Page opened by ${page.owner}`}</span></header>
      <Sandbox id={page.extension} name={page.name} c={page.contribution} context={{ type: "public", data: page.data }}
        answer={async (method, args) => {
          if (method !== "visitor.answer") throw new Error(t("This method is not available on a public page."));
          await call("POST", url, { value: args[0] ?? null });
        }} />
      <footer className="muted">{t`Your answers are sent to ${page.owner}. Never enter a password here.`}</footer>
    </div>
  );
}
