<script lang="ts">
  import { Tabs as TabsPrimitive } from "bits-ui";

  let { value = $bindable(""), ...rest }: TabsPrimitive.RootProps = $props();
</script>

<TabsPrimitive.Root bind:value {...rest} />
