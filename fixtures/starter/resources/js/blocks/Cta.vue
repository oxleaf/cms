<script setup lang="ts">
import type { BlockOf } from "@oxleaf/core";
import { OxleafLink } from "@oxleaf/vue/inertia";

defineProps<{ block: BlockOf<"cta"> }>();
</script>

<template>
  <div>
    <OxleafLink
      :link="block.link"
      class="inline-block rounded bg-rust px-5 py-3 font-semibold text-paper"
    >
      {{ block.label }}
    </OxleafLink>
  </div>
</template>
