<script setup lang="ts">
import { RichText, type BlockOf } from "@oxleaf/vue";

defineProps<{ block: BlockOf<"text"> }>();
</script>

<template>
  <RichText :doc="block.body" />
</template>
