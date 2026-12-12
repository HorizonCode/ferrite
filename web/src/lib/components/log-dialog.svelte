<script lang="ts">
  import { LoaderCircle, Search, Send, X } from "@lucide/svelte";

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
  let search = $state("");
  let searchLines = $state("200");
  let searchErrors = $state(false);
  let searchBusy = $state(false);
  let matches = $state<{ text: string; err: boolean }[] | null>(null);
  const streamId = $derived(record.id);
  const shown = $derived(matches ?? logLines);

  async function runSearch(event: SubmitEvent) {
    event.preventDefault();
    if (searchBusy) return;
    searchBusy = true;
    commandError = "";
    const asked = Number.parseInt(searchLines, 10);
    try {
      const result = await api.searchLogs(record.id, {
        grep: search,
        lines: Number.isFinite(asked) ? asked : 200,
        errors: searchErrors,
      });
      matches = result.lines.map((line) => ({ text: line.line, err: line.err }));
    } catch (value) {
      commandError = onError(value);
    } finally {
      searchBusy = false;
    }
  }

  function clearSearch() {
    matches = null;
    search = "";
  }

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
    if (logBox && shown.length > 0) {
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
        <span class="stream-chip" class:is-live={logStreaming && !matches}>
          <span></span>{matches
            ? `${matches.length} ${matches.length === 1 ? "match" : "matches"}`
            : logStreaming
              ? "streaming"
              : "idle"}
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

    <form
      class="stdin-form log-search"
      onsubmit={runSearch}
      aria-label="Search the log files"
    >
      <Search class="h-3.5 w-3.5 shrink-0 text-[var(--muted)]" aria-hidden="true" />
      <input
        class="stdin-input"
        bind:value={search}
        type="search"
        aria-label="Text to find in the last lines"
        placeholder="Find in the last lines…"
        autocomplete="off"
        spellcheck="false"
      />
      <input
        class="log-search-lines"
        bind:value={searchLines}
        type="number"
        min="1"
        max="5000"
        aria-label="How many lines to search"
        title="Lines to search"
      />
      <label class="log-search-toggle">
        <input type="checkbox" bind:checked={searchErrors} />
        errors
      </label>
      <button class="send-button" type="submit" disabled={searchBusy} title="Search">
        {#if searchBusy}<LoaderCircle class="spin" />{:else}<Search />{/if}
        <span>Search</span>
      </button>
      {#if matches}
        <button type="button" class="send-button" onclick={clearSearch} title="Back to the live stream">
          <X />
          <span>Live</span>
        </button>
      {/if}
    </form>

    <div
      bind:this={logBox}
      class="terminal"
      aria-live="polite"
      aria-label={`Logs for ${record.name}`}
    >
      {#if shown.length === 0}
        <p class="terminal-empty">
          <span class="terminal-prompt">$</span>
          {matches ? "No line matches that search." : "Waiting for output…"}
        </p>
      {:else}
        {#each shown as line, lineIndex}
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
      <span>
        {matches
          ? `${matches.length} ${matches.length === 1 ? "match" : "matches"} in the last ${searchLines} lines of each file`
          : `${logLines.length} lines buffered`}
      </span>
    </footer>
  </div>
</dialog>
