<script lang="ts">
  import { RefreshCw, RotateCcw } from "@lucide/svelte";

  import type { ProcessRecord } from "$lib/api";
  import Button from "$lib/components/ui/button/button.svelte";
  import * as Dialog from "$lib/components/ui/dialog/index";
  import SwitchField from "$lib/components/switch-field.svelte";

  type Action = "restart" | "reload";

  type Props = {
    open: boolean;
    record: ProcessRecord | null;
    action: Action;
    onOpenChange: (open: boolean) => void;
    onConfirm: (reloadEnv: boolean) => void;
  };

  let { open, record, action, onOpenChange, onConfirm }: Props = $props();

  let reloadEnv = $state(false);
  const isReload = $derived(action === "reload");

  $effect(() => {
    if (open) reloadEnv = false;
  });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!record) return;
    onConfirm(reloadEnv);
  }
</script>

<Dialog.Root {open} {onOpenChange}>
  {#if record}
    <Dialog.Content class="create-dialog action-dialog">
      <form onsubmit={submit}>
        <div class="create-dialog-head">
          <Dialog.Header>
            <Dialog.Title>
              {isReload ? `Reload ${record.name}` : `Restart ${record.name}`}
            </Dialog.Title>
            <Dialog.Description>
              {#if isReload}
                Replace the running process. With env reload enabled, cluster workers are restarted
                so every worker receives the refreshed keys.
              {:else}
                Stop the process and start it again. Choose whether to merge the daemon's current
                environment into the new run.
              {/if}
            </Dialog.Description>
          </Dialog.Header>
        </div>

        <div class="create-dialog-body">
          <SwitchField
            label="Reload env keys"
            hint="Merge the daemon's environment into the process; matching keys override the ecosystem env."
            bind:checked={reloadEnv}
          />
          <p class="action-dialog-note">Environment keys come from the daemon process, not this browser.</p>
        </div>

        <div class="create-dialog-actions">
          <Button variant="outline" onclick={() => onOpenChange(false)}>Cancel</Button>
          <Button type="submit">
            {#if isReload}<RefreshCw />{:else}<RotateCcw />{/if}
            {isReload ? "Reload process" : "Restart process"}
          </Button>
        </div>
      </form>
    </Dialog.Content>
  {/if}
</Dialog.Root>
