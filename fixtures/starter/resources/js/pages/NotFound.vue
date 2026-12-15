<script setup lang="ts">
import { useSite, useStrings } from "@oxleaf/vue";
import { OxleafLink } from "@oxleaf/vue/inertia";
import { computed } from "vue";

import SiteLayout from "../components/SiteLayout.vue";

const t = useStrings();
const site = useSite();
const home = computed(() => new URL(site.value.url).pathname);
</script>

<template>
  <SiteLayout>
    <h1 class="mb-4 text-4xl font-semibold">{{ t("not_found.title") }}</h1>
    <OxleafLink :href="home" class="underline">{{ t("not_found.home") }}</OxleafLink>
  </SiteLayout>
</template>
