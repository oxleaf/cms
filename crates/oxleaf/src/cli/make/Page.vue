<script setup lang="ts">
import { OxleafBlocks, useLeaf } from "@oxleaf/vue";

import SiteLayout from "../components/SiteLayout.vue";

const page = useLeaf<"page">();
</script>

<template>
  <SiteLayout :alternates="page.alternates">
    <h1 class="mb-8 text-4xl font-semibold">{{ page.leaf.title }}</h1>
    <div class="flex flex-col gap-8">
      <OxleafBlocks :blocks="page.fields.blocks" />
    </div>
  </SiteLayout>
</template>
