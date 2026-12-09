<script setup lang="ts">
import type { BlockOf } from "@oxleaf/core";
import { OxleafImage } from "@oxleaf/vue";

defineProps<{ block: BlockOf<"hero"> }>();
</script>

<template>
  <section class="relative overflow-hidden rounded-lg bg-ink text-paper">
    <OxleafImage
      v-if="block.image"
      :asset="block.image"
      transform="wide"
      sizes="(min-width: 56rem) 56rem, 100vw"
      loading="eager"
      class="absolute inset-0 h-full w-full object-cover opacity-40"
    />
    <div class="relative px-8 py-16">
      <p class="text-3xl font-semibold">{{ block.heading }}</p>
      <p v-if="block.subheading" class="mt-2 text-lg">{{ block.subheading }}</p>
    </div>
  </section>
</template>
