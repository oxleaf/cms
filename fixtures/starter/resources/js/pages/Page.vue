<script setup lang="ts">
import type { LeafRef } from "@oxleaf/core";
import { OxleafBlocks, useLeaf } from "@oxleaf/vue";
import { computed } from "vue";

import ArticleCard from "../components/ArticleCard.vue";
import SiteLayout from "../components/SiteLayout.vue";

const page = useLeaf<"page">();
const articles = computed(() => (page.value.data["articles"] ?? []) as LeafRef<"article">[]);
</script>

<template>
  <SiteLayout :alternates="page.alternates">
    <h1 class="mb-8 text-4xl font-semibold">{{ page.leaf.title }}</h1>
    <div class="flex flex-col gap-8">
      <OxleafBlocks :blocks="page.fields.blocks" />
    </div>
    <ul v-if="articles.length > 0" class="mt-8 divide-y divide-ink/10">
      <li v-for="article in articles" :key="article.id">
        <ArticleCard :article="article" />
      </li>
    </ul>
  </SiteLayout>
</template>
