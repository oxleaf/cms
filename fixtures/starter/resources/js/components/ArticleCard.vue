<script setup lang="ts">
import type { LeafRef } from "@oxleaf/core";
import { OxleafImage, useSite } from "@oxleaf/vue";
import { OxleafLink } from "@oxleaf/vue/inertia";
import { computed } from "vue";

import { formatDate } from "../date";

const props = defineProps<{ article: LeafRef<"article"> }>();

const site = useSite();
const published = computed(() =>
  formatDate(props.article.fields?.published_at ?? null, site.value.locale),
);
</script>

<template>
  <OxleafLink :href="article.href" class="flex gap-4 py-4">
    <OxleafImage
      v-if="article.fields?.hero_image"
      :asset="article.fields.hero_image"
      transform="card"
      sizes="12rem"
      class="h-24 w-36 rounded object-cover"
    />
    <span class="flex flex-col">
      <span class="text-lg font-semibold">{{ article.title }}</span>
      <time
        v-if="published"
        :datetime="article.fields?.published_at ?? undefined"
        class="text-sm text-ink/70"
      >
        {{ published }}
      </time>
    </span>
  </OxleafLink>
</template>
