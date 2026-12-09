<script setup lang="ts">
import { OxleafBlocks, useLeaf } from "@oxleaf/vue";

const page = useLeaf<"page">();
</script>

<template>
  <main>
    <h1>{{ page.fields.title }}</h1>
    <OxleafBlocks :blocks="page.fields.blocks" />
  </main>
</template>
