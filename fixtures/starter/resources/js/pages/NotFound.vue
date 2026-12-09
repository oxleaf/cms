<script setup lang="ts">
import { useSite } from "@oxleaf/vue";
import { OxleafLink } from "@oxleaf/vue/inertia";
import { computed } from "vue";

import SiteLayout from "../components/SiteLayout.vue";
import { t } from "../strings";

const site = useSite();
const home = computed(() => new URL(site.value.url).pathname);
</script>

<template>
  <SiteLayout>
    <h1 class="mb-4 text-4xl font-semibold">{{ t(site.locale, "notFound.title") }}</h1>
    <OxleafLink :href="home" class="underline">{{ t(site.locale, "notFound.home") }}</OxleafLink>
  </SiteLayout>
</template>
