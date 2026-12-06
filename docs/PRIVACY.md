# Privacy

Maroon's Personal is local-first. It has **no telemetry, analytics, crash reporting or update check**. Logs, history and settings stay in
`%LOCALAPPDATA%\MaroonsPersonal`. API keys are stored in Windows Credential Manager, never in the database or files.

## Every network connection the app can make

| When | Destination | What is sent |
|---|---|---|
| You run Network → Diagnostics | Your default gateway (ICMP echo); `1.1.1.1` (Cloudflare, ICMP echo); the host you typed (DNS lookup through your normal DNS servers, then a TCP connection to port 443 that is closed immediately) | Ping packets with the payload `MaroonsPersonalDiag`; a DNS query; a TCP handshake |
| You click Ping ×10 or Traceroute | The host you typed | ICMP echo requests (traceroute uses increasing TTL) |
| AI Assistant with Ollama (opt-in) | `http://127.0.0.1:11434` or `http://localhost:…` only | The previewed, redacted request (stays on this PC) |
| AI Assistant with Anthropic (opt-in) | `https://api.anthropic.com/v1/messages` | The previewed, redacted request + your API key header |
| AI Assistant with an OpenAI-compatible provider (opt-in) | The https base URL you enter (default `https://api.openai.com`) + `/v1/chat/completions` | The previewed, redacted request + your API key header |
| WebView2 missing at install time | Microsoft's WebView2 bootstrapper | Standard installer download (NSIS/MSI only) |

Launching a game or opening a link from the app hands the URL to Windows; the app itself sends nothing. The only built-in web links are
documentation pages you click on yourself (for example Microsoft's RAMMap page on the Memory page); they open in your default browser.

Quick action **Flush DNS cache** runs Windows' own `ipconfig /flushdns`, which clears a local cache and sends nothing.

## AI assistant rules

- Off by default; the app is fully usable without it.
- Before anything is sent you see the exact URL, headers (key masked) and JSON body. Nothing is sent until you click **Send**; each preview can be used once.
- Redaction (on by default, per kind): user name, home-folder paths, PC name, IPv4/IPv6 addresses, MAC addresses, serial numbers. The fixed
  prompt text contains no personal names.
- The assistant cannot run commands or change settings. Its suggestions are limited to buttons that open pages in this app.
- Requests are logged locally with provider, URL and size only (not the content, never the key).

## When the app is not running

Quitting (tray menu → Quit) stops everything and puts back any performance mode the app switched (power mode and fan mode) and reverts an applied profile (power plan and process priorities). The app installs **no services, drivers or scheduled tasks** and leaves **no background
process** behind (checked on the reference PC: after the app stopped, none of its processes, including its WebView2 helpers, remained, and
there were no services, scheduled tasks, Run-key or Startup-folder entries, or drivers). Closing the window with X only hides it to the tray
while "Closing the window keeps the app in the tray" is on; the first time, a notification says so.

What stays after quitting:
- History and settings in `%LOCALAPPDATA%\MaroonsPersonal`.
- A login entry, only if you turned on Launch at login (off by default).
- If you installed the optional performance helper: its script in `Program Files\MaroonsPersonal` and a scheduled task with no
  triggers (it never starts by itself and is not running). Remove it on the Performance modes page.
- Windows settings you changed on purpose through the app (for example a power plan or an app's GPU preference). These are ordinary
  Windows settings and stay until you change them back.
