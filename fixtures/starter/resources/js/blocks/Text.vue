<script setup lang="ts">
import type { BlockOf } from "@oxleaf/core";
import { RichText } from "@oxleaf/vue";

defineProps<{ block: BlockOf<"text"> }>();
</script>

<template>
  <RichText :doc="block.body" class="rich-text" />
</template>
