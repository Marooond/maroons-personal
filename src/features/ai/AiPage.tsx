import { useState } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Dialog } from "radix-ui";
import { CloudOff, KeyRound, Send, ShieldCheck, Sparkles } from "lucide-react";
import { Page, PageHeader } from "@/components/PageHeader";
import { Button, Input, Panel, Select, Toggle, cx } from "@/components/ui";
import { ErrorState, LoadingBlock } from "@/components/States";
import { errorMessage, invoke, inTauri } from "@/lib/ipc";
import { useSettings, type Settings } from "@/lib/settings";
import { toast } from "@/lib/toast";

interface Status {
  enabled: boolean;
  provider: string;
  model: string;
  hasKey: boolean;
  ollama: { reachable: boolean; models: string[] } | null;
  configured: boolean;
}
interface Preview {
  id: string;
  url: string;
  headers: [string, string][];
  body: unknown;
  external: boolean;
  provider: string;
}
interface Answer {
  answer: string;
  suggestions: { id: string; label: string; target: string }[];
}

const INTENTS = [
  { value: "summarise_health", label: "Summarise my PC's health" },
  { value: "explain_metric", label: "Explain a metric" },
  { value: "interpret_errors", label: "Explain recent Windows errors (Event Log)" },
  { value: "troubleshoot", label: "Ask a question" },
] as const;

function Setup({ s, status, onChange }: { s: Settings["ai"]; status?: Status; onChange: (p: Partial<Settings["ai"]>) => void }) {
  const [key, setKey] = useState("");
  const qc = useQueryClient();
  const saveKey = () =>
    invoke("set_ai_key", { provider: s.provider, key })
      .then(() => (setKey(""), toast.success("Key saved in Windows Credential Manager"), qc.invalidateQueries({ queryKey: ["ai-status"] })))
      .catch((e) => toast.error("Key not saved", errorMessage(e)));
  return (
    <Panel title="Assistant settings">
      <div className="max-w-3xl space-y-3">
        <Toggle label="Use the AI assistant" description="Off by default. The app works fully without it." checked={s.enabled} onChange={(v) => onChange({ enabled: v })} />
        <div className="flex flex-wrap items-end gap-2">
          <Select
            label="Provider"
            value={s.provider}
            onChange={(v) => onChange({ provider: v, model: "" })}
            options={[
              { value: "ollama", label: "Ollama (runs on this PC, fully offline)" },
              { value: "anthropic", label: "Anthropic (cloud)" },
              { value: "openai", label: "OpenAI-compatible (cloud)" },
            ]}
            className="w-72"
          />
          {s.provider === "ollama" && status?.ollama?.models.length ? (
            <Select label="Model" value={s.model} onChange={(v) => onChange({ model: v })} options={[{ value: "", label: "Choose…" }, ...status.ollama.models.map((m) => ({ value: m, label: m }))]} className="w-56" />
          ) : (
            <Input key={`model-${s.provider}`} label="Model" placeholder={s.provider === "anthropic" ? "e.g. claude-sonnet-5-5" : s.provider === "openai" ? "e.g. gpt-…" : "e.g. llama3.2"} defaultValue={s.model} onBlur={(e) => onChange({ model: e.target.value.trim() })} className="w-56" />
          )}
          {s.provider !== "anthropic" && <Input key={`url-${s.provider}`} label={s.provider === "ollama" ? "Ollama address" : "API base URL (https)"} defaultValue={s.provider === "ollama" ? s.baseUrl : s.baseUrl.includes("11434") ? "https://api.openai.com" : s.baseUrl} onBlur={(e) => onChange({ baseUrl: e.target.value.trim() })} className="w-64" />}
        </div>
        {s.provider !== "ollama" && (
          <div className="flex flex-wrap items-end gap-2">
            <Input label="API key (stored in Windows Credential Manager, never in the app's files)" type="password" autoComplete="off" value={key} onChange={(e) => setKey(e.target.value)} className="w-96" />
            <Button onClick={saveKey} disabled={!key} icon={<KeyRound className="size-4" />}>
              Save key
            </Button>
            {status?.hasKey && (
              <Button variant="ghost" onClick={() => invoke("delete_ai_key", { provider: s.provider }).then(() => qc.invalidateQueries({ queryKey: ["ai-status"] }))}>
                Remove saved key
              </Button>
            )}
            <span className="text-xs text-muted">{status?.hasKey ? "A key is saved." : "No key saved."}</span>
          </div>
        )}
        <fieldset>
          <legend className="mb-1 text-xs text-muted">Hide before sending (on by default)</legend>
          <div className="grid grid-cols-3 gap-x-6">
            {(
              [
                ["redactUsernames", "User names"],
                ["redactPaths", "Home folder paths"],
                ["redactHostnames", "PC name"],
                ["redactIps", "IP addresses"],
                ["redactMacs", "MAC addresses"],
                ["redactSerials", "Serial numbers"],
              ] as const
            ).map(([k, label]) => (
              <label key={k} className="flex items-center gap-2 py-1 text-sm">
                <input type="checkbox" checked={s[k]} onChange={(e) => onChange({ [k]: e.target.checked })} />
                {label}
              </label>
            ))}
          </div>
        </fieldset>
      </div>
    </Panel>
  );
}

export default function AiPage() {
  const settings = useSettings((x) => x.settings);
  const update = useSettings((x) => x.update);
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const status = useQuery({ queryKey: ["ai-status", settings.ai], queryFn: () => invoke<Status>("ai_status"), enabled: inTauri });
  // Other pages can open the assistant with a question filled in (it is still only sent after the preview).
  const [intent, setIntent] = useState<(typeof INTENTS)[number]["value"]>(() => (params.get("intent") === "troubleshoot" ? "troubleshoot" : "summarise_health"));
  const [question, setQuestion] = useState(() => (params.get("q") ?? "").slice(0, 500));
  const [metric, setMetric] = useState("memory.usedPercent");
  const [preview, setPreview] = useState<Preview | null>(null);
  const [busy, setBusy] = useState(false);
  const [answer, setAnswer] = useState<Answer | null>(null);
  const ai = settings.ai;
  const onChange = (p: Partial<Settings["ai"]>) => void update({ ai: { ...ai, ...p } });

  const prepare = async () => {
    setAnswer(null);
    try {
      setPreview(await invoke<Preview>("prepare_ai", { intent, question, metric }));
    } catch (e) {
      toast.error("Can't prepare the request", errorMessage(e));
    }
  };
  const send = async () => {
    if (!preview) return;
    setBusy(true);
    try {
      setAnswer(await invoke<Answer>("send_ai", { id: preview.id }));
      setPreview(null);
    } catch (e) {
      toast.error("No answer", errorMessage(e));
      setPreview(null);
    } finally {
      setBusy(false);
    }
  };
  const cancel = () => {
    if (preview) void invoke("cancel_ai", { id: preview.id });
    setPreview(null);
  };

  return (
    <Page>
      <PageHeader title="AI Assistant" description="Optional. It explains, summarises and suggests; it cannot change anything on your PC. You always see exactly what would be sent before anything leaves this app." />
      <div className="space-y-4">
        <Setup s={ai} status={status.data} onChange={onChange} />
        {status.isLoading ? (
          <LoadingBlock rows={3} />
        ) : status.error ? (
          <ErrorState message={errorMessage(status.error)} onRetry={() => status.refetch()} />
        ) : !status.data?.configured ? (
          <Panel>
            <div role="status" className="flex items-start gap-3 text-sm">
              <CloudOff className="mt-0.5 size-5 text-muted" aria-hidden />
              <div>
                <div className="font-semibold">Not configured</div>
                <div className="text-muted">
                  {!ai.enabled
                    ? "The assistant is off. Everything else in the app works without it."
                    : ai.provider === "ollama"
                      ? status.data?.ollama?.reachable
                        ? "Ollama is running. Choose a model above."
                        : `Ollama is not reachable at ${ai.baseUrl}. Install it from ollama.com and pull a model, or pick a cloud provider.`
                      : !status.data?.hasKey
                        ? "Save an API key above."
                        : "Enter a model name above."}
                </div>
              </div>
            </div>
          </Panel>
        ) : (
          <Panel title="Ask">
            <div className="flex flex-wrap items-end gap-2">
              <Select label="What do you want?" value={intent} onChange={setIntent} options={[...INTENTS]} className="w-80" />
              {intent === "explain_metric" && (
                <Select
                  label="Metric"
                  value={metric}
                  onChange={setMetric}
                  options={[
                    { value: "memory.usedPercent", label: "Memory used" },
                    { value: "memory.commitPercent", label: "Commit charge" },
                    { value: "cpu.total", label: "CPU" },
                    { value: "gpu.maxTemp", label: "GPU temperature" },
                    { value: "disk.active", label: "Disk active time" },
                  ]}
                  className="w-56"
                />
              )}
              {(intent === "troubleshoot" || intent === "summarise_health") && <Input label="Your question (optional)" value={question} onChange={(e) => setQuestion(e.target.value)} className="w-96" />}
              <Button variant="primary" onClick={prepare} icon={<Sparkles className="size-4" />}>
                Preview request
              </Button>
            </div>
          </Panel>
        )}
        {answer && (
          <Panel title="Answer">
            <div className="selectable whitespace-pre-wrap text-sm">{answer.answer}</div>
            {answer.suggestions.length > 0 && (
              <div className="mt-3 flex flex-wrap gap-2">
                {answer.suggestions.map((s) => (
                  <Button key={s.id} size="sm" onClick={() => (s.target.startsWith("ms-settings:") ? invoke("open_settings_page", { page: s.target }) : navigate(s.target))}>
                    {s.label}
                  </Button>
                ))}
              </div>
            )}
            <p className="mt-2 text-xs text-muted">Suggestions only open the relevant page; any change still goes through its normal confirmation.</p>
          </Panel>
        )}
      </div>
      <Dialog.Root open={!!preview} onOpenChange={(o) => !o && !busy && cancel()}>
        <Dialog.Portal>
          <Dialog.Overlay className="fixed inset-0 z-50 bg-black/55" />
          <Dialog.Content className="fixed left-1/2 top-1/2 z-50 max-h-[88vh] w-[760px] max-w-[95vw] -translate-x-1/2 -translate-y-1/2 overflow-y-auto rounded-2xl border border-border bg-panel p-6 shadow-2xl">
            <Dialog.Title className="mb-1 flex items-center gap-2 text-base font-semibold">
              <ShieldCheck className="size-5 text-accent" aria-hidden />
              {preview?.external ? `This will be sent to ${preview.provider} over the internet` : "This will be sent to Ollama on this PC"}
            </Dialog.Title>
            <Dialog.Description className="mb-3 text-xs text-muted">This is the exact request, after redaction. The API key is added when sending and is not shown. Nothing is sent until you click Send.</Dialog.Description>
            {preview && (
              <>
                <div className="num mb-2 text-xs">
                  POST <span className="selectable">{preview.url}</span>
                </div>
                <ul className="num mb-2 text-xs text-muted">
                  {preview.headers.map(([k, v]) => (
                    <li key={k}>
                      {k}: {v}
                    </li>
                  ))}
                </ul>
                <pre className={cx("selectable max-h-[50vh] overflow-auto rounded-lg bg-hover p-3 text-[11px]")}>{JSON.stringify(preview.body, null, 2)}</pre>
              </>
            )}
            <div className="mt-4 flex justify-end gap-2">
              <Button onClick={cancel} disabled={busy}>
                Cancel
              </Button>
              <Button variant="primary" onClick={send} loading={busy} icon={<Send className="size-4" />}>
                Send
              </Button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </Page>
  );
}
