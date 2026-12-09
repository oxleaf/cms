<script setup lang="ts">
import type { BlockOf } from "@oxleaf/core";
import { OxleafBlocks } from "@oxleaf/vue";

defineProps<{ block: BlockOf<"columns"> }>();
</script>

<template>
  <div class="grid gap-8 md:grid-flow-col md:auto-cols-fr">
    <OxleafBlocks :blocks="block.columns" />
  </div>
</template>
