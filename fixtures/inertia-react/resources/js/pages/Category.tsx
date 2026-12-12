import { useLeaf } from "@oxleaf/react";

import SiteLayout from "../components/SiteLayout";
import type { CategoryFields } from "../types";

export default function Category() {
  const category = useLeaf();
  const fields = category.fields as unknown as CategoryFields;
  return (
    <SiteLayout>
      <h1>{category.leaf.title}</h1>
      {fields.description ? <p>{fields.description}</p> : null}
    </SiteLayout>
  );
}
