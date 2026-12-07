<template>
  <div>{{ count }}</div>
</template>
<script setup>
import { ref } from 'vue';
const count = ref(0);
function inc() {
  count.value += 1;
}
</script>
