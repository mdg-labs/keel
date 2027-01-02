import { Avatar as AvatarRoot, AvatarFallback, AvatarGroup } from "@/components/ui/avatar";
import { cn } from "@/lib/utils";

/** The most people an avatar stack shows before it collapses the rest into "+n". */
export const MAX_AVATARS = 3;

export type AvatarSize = "default" | "large";

/** `default` is 20 px, used in rows, cards and chips; no surface of the app uses `large`, 24 px. */
const SIZES: Record<AvatarSize, string> = {
  default: "[--avatar-size:--spacing(5)]",
  large: "[--avatar-size:--spacing(6)]",
};

export type AvatarPerson = {
  id: string;
  name: string;
  /** Shown instead of the initials of `name`, for a person who has none to show (`?`). */
  initials?: string;
};

function initialsOf(name: string): string {
  return name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((word) => Array.from(word)[0]?.toUpperCase())
    .join("");
}

// The Meta size with the coss avatar's own line height.
const AVATAR = "border border-avatar-border text-meta/none";

// A muted avatar is the card colour with muted initials, which keeps their contrast; it is drawn
// without an opacity.
const TEXT = { normal: "text-avatar-foreground", muted: "text-muted-foreground" };
const FILL = { normal: "bg-avatar", muted: "bg-card" };

/** A person as initials on the avatar colour, named for assistive technology. */
export function Avatar({
  person,
  size = "default",
  muted,
  className,
}: {
  person: AvatarPerson;
  size?: AvatarSize;
  /** The avatar of a done item's card: muted initials on the card colour. */
  muted?: boolean;
  className?: string;
}) {
  return (
    <AvatarRoot
      aria-label={person.name}
      className={cn(AVATAR, SIZES[size], TEXT[muted ? "muted" : "normal"], className)}
      data-slot="avatar-mark"
      role="img"
    >
      <AvatarFallback className={FILL[muted ? "muted" : "normal"]}>
        {person.initials ?? initialsOf(person.name)}
      </AvatarFallback>
    </AvatarRoot>
  );
}

/**
 * The people on an item: up to three avatars, then "+n" for the rest, and a dashed empty avatar
 * for nobody.
 */
export function AvatarStack({
  people,
  size = "default",
  muted,
  className,
}: {
  people: readonly AvatarPerson[];
  size?: AvatarSize;
  /** The avatars of a done item's card: muted initials on the card colour, with no opacity. */
  muted?: boolean;
  className?: string;
}) {
  if (people.length === 0) {
    return (
      <span
        aria-label="No one assigned"
        className={cn(
          "inline-flex size-(--avatar-size) shrink-0 rounded-full border border-muted-foreground border-dashed",
          SIZES[size],
          className,
        )}
        data-slot="avatar-empty"
        role="img"
      />
    );
  }
  const shown = people.slice(0, MAX_AVATARS);
  const rest = people.length - shown.length;
  return (
    <AvatarGroup className={cn(SIZES[size], className)} data-slot="avatar-stack">
      {shown.map((person) => (
        <Avatar key={person.id} muted={muted} person={person} size={size} />
      ))}
      {rest > 0 ? (
        <AvatarRoot
          aria-label={`${rest} more`}
          className={cn(AVATAR, SIZES[size], TEXT[muted ? "muted" : "normal"])}
          data-slot="avatar-more"
          role="img"
        >
          <AvatarFallback className={FILL[muted ? "muted" : "normal"]}>+{rest}</AvatarFallback>
        </AvatarRoot>
      ) : null}
    </AvatarGroup>
  );
}
