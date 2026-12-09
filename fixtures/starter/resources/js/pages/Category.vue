<script setup lang="ts">
import type { LeafRef } from "@oxleaf/core";
import { useLeaf } from "@oxleaf/vue";
import { computed } from "vue";

import ArticleCard from "../components/ArticleCard.vue";
import SiteLayout from "../components/SiteLayout.vue";
import { t } from "../strings";

const category = useLeaf<"category">();
const articles = computed(() => (category.value.data["articles"] ?? []) as LeafRef<"article">[]);
</script>

<template>
  <SiteLayout :alternates="category.alternates">
    <h1 class="mb-4 text-4xl font-semibold">{{ category.leaf.title }}</h1>
    <p v-if="category.fields.description" class="mb-8 text-lg">{{ category.fields.description }}</p>
    <ul v-if="articles.length > 0" class="divide-y divide-ink/10">
      <li v-for="article in articles" :key="article.id">
        <ArticleCard :article="article" />
      </li>
    </ul>
    <p v-else>{{ t(category.site.locale, "category.empty") }}</p>
  </SiteLayout>
</template>
