<script setup lang="ts">
import { useLeaf } from "@oxleaf/vue";

const page = useLeaf<"page">();
</script>

<template>
  <main>
    <h1>{{ page.fields.title }}</h1>
  </main>
</template>
