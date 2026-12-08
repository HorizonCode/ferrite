<script lang="ts">
  import { LoaderCircle, Send, X } from "@lucide/svelte";

  import { api, type LogEvent, type ProcessRecord } from "$lib/api";
  import { isRunning, statusLabel } from "$lib/format";

  interface LogLine {
    text: string;
    err: boolean;
  }

  type Props = {
    record: ProcessRecord;
    tokenVersion: number;
    onClose: () => void;
    onError: (value: unknown) => string;
  };

  let { record, tokenVersion, onClose, onError }: Props = $props();

  let logLines = $state<LogLine[]>([]);
  let logStreaming = $state(false);
  let logBox: HTMLDivElement | undefined = $state();
  let logDialog: HTMLDialogElement | undefined = $state();
  let commandDraft = $state("");
  let commandSending = $state(false);
  let commandNote = $state("");
  let commandError = $state("");
  const streamId = $derived(record.id);

  async function sendInput() {
    const line = commandDraft.trim();
    if (!line || commandSending) return;
    commandSending = true;
    commandError = "";
    commandNote = "";
    try {
      await api.input(record.id, line);
      commandDraft = "";
      commandNote = "line sent";
    } catch (value) {
      commandError = onError(value);
    } finally {
      commandSending = false;
    }
  }

  $effect(() => {
    const id = streamId;
    void tokenVersion;
    logLines = [];
    logStreaming = false;

    const source = new EventSource(api.logUrl(id));
    source.onopen = () => {
      logStreaming = true;
    };
    source.onerror = () => {
      logStreaming = false;
    };
    source.onmessage = (event) => {
      let data: LogEvent;
      try {
        data = JSON.parse(event.data) as LogEvent;
      } catch {
        return;
      }
      if (data.channel !== "log_out" && data.channel !== "log_err") return;
      const line = { text: data.line ?? "", err: data.channel === "log_err" };
      logLines = [...logLines.slice(-499), line];
    };
    return () => source.close();
  });

  $effect(() => {
    void streamId;
    commandDraft = "";
    commandNote = "";
    commandError = "";
  });

  $effect(() => {
    if (logDialog && !logDialog.open) logDialog.showModal();
  });

  $effect(() => {
    document.body.classList.add("has-dialog");
    return () => document.body.classList.remove("has-dialog");
  });

  $effect(() => {
    if (logBox && logLines.length > 0) {
      logBox.scrollTop = logBox.scrollHeight;
    }
  });
</script>

<dialog
  bind:this={logDialog}
  class="log-dialog"
  aria-labelledby="log-title"
  onclose={onClose}
  onclick={(event) => {
    if (event.target === event.currentTarget) onClose();
  }}
>
  <div class="log-shell">
    <header class="log-head">
      <div class="log-title-block">
        <p class="kicker">Output stream / ID {record.id}</p>
        <div class="log-title-line">
          <h2 id="log-title">{record.name}</h2>
          <span class="status-pill status-{record.status}">
            <span class="status-dot"></span>
            {statusLabel(record.status)}
          </span>
        </div>
        <p class="log-script" title={record.script}>{record.script}</p>
      </div>
      <div class="log-tools">
        <span class="stream-chip" class:is-live={logStreaming}>
          <span></span>{logStreaming ? "streaming" : "idle"}
        </span>
        <button
          class="icon-button"
          type="button"
          aria-label="Close log stream"
          title="Close log stream"
          onclick={onClose}
        >
          <X />
        </button>
      </div>
    </header>

    <div
      bind:this={logBox}
      class="terminal"
      aria-live="polite"
      aria-label={`Logs for ${record.name}`}
    >
      {#if logLines.length === 0}
        <p class="terminal-empty"><span class="terminal-prompt">$</span> Waiting for output…</p>
      {:else}
        {#each logLines as line, lineIndex}
          <p class="terminal-line" class:is-error={line.err}>
            <span class="line-number">{String(lineIndex + 1).padStart(3, "0")}</span>
            <span class="line-text">{line.text}</span>
          </p>
        {/each}
      {/if}
    </div>

    <form
      class="stdin-form"
      onsubmit={(event) => {
        event.preventDefault();
        void sendInput();
      }}
    >
      <span class="stdin-prompt" aria-hidden="true">$</span>
      <input
        class="stdin-input"
        bind:value={commandDraft}
        type="text"
        aria-label="Send a line to standard input"
        placeholder={isRunning(record) ? "Send a line to stdin…" : "Process is not running"}
        autocomplete="off"
        spellcheck="false"
        disabled={!isRunning(record) || commandSending}
      />
      <button
        class="send-button"
        type="submit"
        title="Send input"
        aria-label="Send input"
        disabled={!isRunning(record) || commandSending || !commandDraft.trim()}
      >
        {#if commandSending}<LoaderCircle class="spin" />{:else}<Send />{/if}
        <span>Send</span>
      </button>
    </form>
    {#if commandError}
      <p class="stdin-note is-error">{commandError}</p>
    {:else if commandNote}
      <p class="stdin-note">{commandNote}</p>
    {/if}

    <footer class="log-foot">
      <span>stdout + stderr / enter sends a line</span>
      <span>{logLines.length} lines buffered</span>
    </footer>
  </div>
</dialog>
