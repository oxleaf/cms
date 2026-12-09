// The component of every block type, by block handle.
import Columns from "./blocks/Columns.vue";
import Column from "./blocks/Column.vue";
import Cta from "./blocks/Cta.vue";
import Gallery from "./blocks/Gallery.vue";
import Hero from "./blocks/Hero.vue";
import Image from "./blocks/Image.vue";
import Quote from "./blocks/Quote.vue";
import Text from "./blocks/Text.vue";

export const blocks = {
  hero: Hero,
  columns: Columns,
  column: Column,
  text: Text,
  quote: Quote,
  cta: Cta,
  image: Image,
  gallery: Gallery,
};
