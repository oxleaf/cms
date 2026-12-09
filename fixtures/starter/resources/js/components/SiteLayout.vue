<script setup lang="ts">
import type { Alternate } from "@oxleaf/core";
import { useLayoutLeaf, useSite } from "@oxleaf/vue";
import { OxleafLink } from "@oxleaf/vue/inertia";
import { computed } from "vue";

import { t } from "../strings";
import MainMenu from "./MainMenu.vue";

const props = withDefaults(defineProps<{ alternates?: Alternate[] }>(), { alternates: () => [] });

const site = useSite();
const settings = useLayoutLeaf<"settings">("settings");

const home = computed(() => new URL(site.value.url).pathname);
const siteName = computed(() => settings.value?.fields.site_name ?? site.value.name);
const otherSites = computed(() => props.alternates.filter((alternate) => !alternate.current));
const socialLinks = computed(() => settings.value?.fields.social_links ?? []);
const networks: Record<string, string> = {
  mastodon: "Mastodon",
  linkedin: "LinkedIn",
  github: "GitHub",
};
</script>

<template>
  <div class="flex min-h-screen flex-col bg-paper text-ink">
    <header class="border-b border-ink/10">
      <div class="mx-auto flex max-w-4xl flex-wrap items-center justify-between gap-4 px-4 py-4">
        <OxleafLink :href="home" class="text-lg font-semibold">
          {{ siteName }}
        </OxleafLink>
        <MainMenu />
        <div v-if="otherSites.length > 0" class="text-sm">
          <span class="sr-only">{{ t(site.locale, "language.switch") }}</span>
          <a
            v-for="alternate in otherSites"
            :key="alternate.site"
            :href="alternate.url"
            :hreflang="alternate.locale"
            :lang="alternate.locale"
            class="underline"
          >
            {{ alternate.name }}
          </a>
        </div>
      </div>
    </header>

    <main class="mx-auto w-full max-w-4xl flex-1 px-4 py-10">
      <slot />
    </main>

    <footer class="border-t border-ink/10 text-sm">
      <div class="mx-auto flex max-w-4xl flex-wrap gap-4 px-4 py-6">
        <a v-if="settings?.fields.contact_email" :href="`mailto:${settings.fields.contact_email}`">
          {{ settings.fields.contact_email }}
        </a>
        <template v-for="social in socialLinks" :key="social._uid">
          <OxleafLink v-if="social.link" :link="social.link">{{
            networks[social.network ?? ""] ?? social.network
          }}</OxleafLink>
        </template>
      </div>
    </footer>
  </div>
</template>
