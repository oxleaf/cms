import {
  embedMarkup,
  type EmbedConsent,
  type EmbedMarkup,
  type EmbedValue,
  type ImageMarkup,
  type ImageOptions,
} from "@oxleaf/core";
import { useEffect, useRef, useState, type CSSProperties, type JSX } from "react";
import { useOxleafContext } from "./provider.js";

/** The props of `OxleafEmbed`. */
export interface OxleafEmbedProps {
  embed: EmbedValue | null | undefined;
  /** The poster's transform. */
  transform?: string;
  /** The poster's `sizes`. */
  sizes?: string;
  /** Asked before the player loads, instead of the provider's `embedConsent`. */
  consent?: EmbedConsent;
  /** The class of the wrapper. */
  className?: string;
}

function Poster({ markup, style }: { markup: ImageMarkup; style: CSSProperties }): JSX.Element {
  const { src, srcset, ...img } = markup.img;
  const element = <img {...img} src={src || undefined} srcSet={srcset} style={style} />;
  if (markup.sources.length === 0) return element;
  return (
    <picture>
      {markup.sources.map((source) => (
        <source key={source.type} type={source.type} srcSet={source.srcset} sizes={source.sizes} />
      ))}
      {element}
    </picture>
  );
}

function Player({
  markup,
  allowed,
  className,
}: {
  markup: EmbedMarkup;
  allowed: () => boolean | Promise<boolean>;
  className: string | undefined;
}): JSX.Element {
  const [playing, setPlaying] = useState(false);
  const asking = useRef(false);
  const frame = useRef<HTMLIFrameElement>(null);
  const { provider, title, poster, iframe, styles } = markup;

  useEffect(() => {
    // The button that had the focus is gone.
    if (playing) frame.current?.focus();
  }, [playing]);

  async function play() {
    if (asking.current) return;
    asking.current = true;
    try {
      if ((await allowed()) === true) setPlaying(true);
    } finally {
      asking.current = false;
    }
  }

  return (
    <div className={className} data-oxleaf-embed={provider} style={styles.wrapper}>
      {playing ? (
        <iframe
          ref={frame}
          src={iframe.src}
          title={iframe.title}
          allow={iframe.allow}
          referrerPolicy={iframe.referrerpolicy}
          style={styles.iframe}
          allowFullScreen
        />
      ) : (
        <button type="button" style={styles.button} onClick={() => void play()}>
          {poster === null ? null : <Poster markup={poster} style={styles.poster} />}
          <svg viewBox="0 0 68 48" width="68" height="48" aria-hidden="true" style={styles.icon}>
            <rect width="68" height="48" rx="12" fill="rgba(0,0,0,.75)" />
            <path d="M27 14v20l18-10z" fill="#fff" />
          </svg>
          <span style={styles.label}>{title}</span>
        </button>
      )}
    </div>
  );
}

/**
 * Renders the player of an embed field: the poster, the title and a play button. The video's
 * provider is contacted only after the visitor presses play and `consent`, or the `embedConsent`
 * of `OxleafProvider`, allows it. `className` goes to the wrapper. It renders nothing for no
 * embed or one that names no video.
 */
export function OxleafEmbed({
  embed,
  transform,
  sizes,
  consent,
  className,
}: OxleafEmbedProps): JSX.Element | null {
  const context = useOxleafContext();
  const ask = consent ?? context?.embedConsent;
  const options: ImageOptions = {};
  if (transform !== undefined) options.transform = transform;
  if (sizes !== undefined) options.sizes = sizes;
  const markup = embedMarkup(embed, options);
  if (markup === null) return null;
  // Another video in the same place starts with its own poster: the key drops the state.
  return (
    <Player
      key={markup.iframe.src}
      markup={markup}
      allowed={() => ask === undefined || ask(embed as EmbedValue)}
      className={className}
    />
  );
}
