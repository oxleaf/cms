// The component of every block type, by block handle.
import type { BlockComponentProps } from "@oxleaf/react";
import type { ComponentType } from "react";

import Column from "./blocks/Column";
import Columns from "./blocks/Columns";
import Cta from "./blocks/Cta";
import Gallery from "./blocks/Gallery";
import Hero from "./blocks/Hero";
import Image from "./blocks/Image";
import Quote from "./blocks/Quote";
import Text from "./blocks/Text";

export const blocks = {
  hero: Hero,
  columns: Columns,
  column: Column,
  text: Text,
  quote: Quote,
  cta: Cta,
  image: Image,
  gallery: Gallery,
} as unknown as Record<string, ComponentType<BlockComponentProps<any>>>;
