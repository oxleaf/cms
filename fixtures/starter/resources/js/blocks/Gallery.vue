<script setup lang="ts">
import type { BlockOf } from "@oxleaf/core";
import { OxleafImage } from "@oxleaf/vue";

defineProps<{ block: BlockOf<"gallery"> }>();
</script>

<template>
  <div class="grid grid-cols-2 gap-4 md:grid-cols-3">
    <OxleafImage
      v-for="image in block.images"
      :key="image.id"
      :asset="image"
      transform="card"
      sizes="(min-width: 48rem) 33vw, 50vw"
      class="w-full rounded"
    />
  </div>
</template>
