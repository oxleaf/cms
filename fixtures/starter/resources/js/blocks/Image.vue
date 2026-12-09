<script setup lang="ts">
import type { BlockOf } from "@oxleaf/core";
import { OxleafImage } from "@oxleaf/vue";

defineProps<{ block: BlockOf<"image"> }>();
</script>

<template>
  <figure>
    <OxleafImage
      :asset="block.image"
      transform="card"
      sizes="(min-width: 56rem) 28rem, 100vw"
      class="w-full rounded"
    />
    <figcaption v-if="block.caption" class="mt-2 text-sm text-ink/70">
      {{ block.caption }}
    </figcaption>
  </figure>
</template>
