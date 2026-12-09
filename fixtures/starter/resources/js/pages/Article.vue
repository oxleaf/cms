<script setup lang="ts">
import { OxleafImage, RichText, useLeaf } from "@oxleaf/vue";
import { OxleafLink } from "@oxleaf/vue/inertia";
import { computed } from "vue";

import SiteLayout from "../components/SiteLayout.vue";
import { formatDate } from "../date";
import { t } from "../strings";

const article = useLeaf<"article">();
const published = computed(() =>
  formatDate(article.value.fields.published_at, article.value.site.locale),
);
</script>

<template>
  <SiteLayout :alternates="article.alternates">
    <article class="flex flex-col gap-6">
      <h1 class="text-4xl font-semibold">{{ article.leaf.title }}</h1>
      <p class="text-sm text-ink/70">
        <template v-if="published">
          {{ t(article.site.locale, "published") }}
          <time :datetime="article.fields.published_at ?? undefined">{{ published }}</time>
        </template>
        <template v-if="article.fields.category">
          ·
          <OxleafLink :href="article.fields.category.href" class="underline">{{
            article.fields.category.title
          }}</OxleafLink>
        </template>
      </p>
      <OxleafImage
        v-if="article.fields.hero_image"
        :asset="article.fields.hero_image"
        transform="wide"
        sizes="(min-width: 56rem) 56rem, 100vw"
        loading="eager"
        class="w-full rounded"
      />
      <p data-oxleaf-field="summary" class="text-xl">{{ article.fields.summary }}</p>
      <RichText :doc="article.fields.body" field="body" class="rich-text" />
    </article>
  </SiteLayout>
</template>
