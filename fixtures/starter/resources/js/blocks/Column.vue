<script setup lang="ts">
import type { BlockOf } from "@oxleaf/core";
import { OxleafBlocks } from "@oxleaf/vue";

defineProps<{ block: BlockOf<"column"> }>();
</script>

<template>
  <div class="flex flex-col gap-4">
    <OxleafBlocks :blocks="block.content" />
  </div>
</template>
