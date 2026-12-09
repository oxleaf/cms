<script setup lang="ts">
import type { BlockOf } from "@oxleaf/core";

defineProps<{ block: BlockOf<"quote"> }>();
</script>

<template>
  <blockquote class="border-l-4 border-leaf pl-6 text-xl italic">
    <p>{{ block.quote }}</p>
    <footer v-if="block.author" class="mt-2 text-sm not-italic">{{ block.author }}</footer>
  </blockquote>
</template>
