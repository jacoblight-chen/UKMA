<script context="module">
export const mod = 1;
</script>
<script>
import { writable } from 'svelte/store';
const count = writable(0);
function inc() {
  count.update((c) => c + 1);
}
</script>
<h1>{count}</h1>
