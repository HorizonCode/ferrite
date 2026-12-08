<script lang="ts">
  import { Select as SelectPrimitive } from "bits-ui";

  type Props = Omit<SelectPrimitive.RootProps, "type" | "value" | "onValueChange"> & {
    value?: string;
    onValueChange?: (value: string) => void;
  };

  let { value = $bindable(""), onValueChange, ...rest }: Props = $props();
</script>

<SelectPrimitive.Root
  type="single"
  {value}
  onValueChange={(next) => {
    value = next;
    onValueChange?.(next);
  }}
  {...rest}
/>
