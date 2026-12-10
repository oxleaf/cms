import { clsx } from "clsx";
import { File, FileText, Film } from "lucide-react";
import { Icon } from "../ui/Icon";

/**
 * An asset's thumbnail: the `img` of its thumbnail URL with `alt`, or, for a file without one
 * (a document, a video), the icon of its kind.
 */
export function AssetThumb({
  url,
  alt,
  kind,
  className,
}: {
  url: string | null | undefined;
  alt: string;
  kind: string | null | undefined;
  className?: string;
}) {
  if (typeof url === "string" && url !== "") {
    return (
      <img
        src={url}
        alt={alt}
        loading="lazy"
        className={clsx("bg-surface-sunken object-cover", className)}
      />
    );
  }
  return (
    <span
      className={clsx("flex items-center justify-center bg-surface-sunken text-muted", className)}
    >
      <Icon
        icon={kind === "document" ? FileText : kind === "video" ? Film : File}
        name={kind ?? "file"}
      />
    </span>
  );
}
