import { openUrl } from "@tauri-apps/plugin-opener";
import { toastManager } from "@/components/ui/toast";

const releaseNotesUrl = (version: string) =>
  `https://github.com/mdg-labs/keel/releases/tag/v${version}`;

/** A link that opens the release notes of `version` in the system browser. */
export function ReleaseNotesLink({ version }: { version: string }) {
  const url = releaseNotesUrl(version);
  return (
    <a
      className="rounded-control underline underline-offset-4 outline-hidden focus-visible:ring-2 focus-visible:ring-brand-ring"
      href={url}
      onClick={(event) => {
        event.preventDefault();
        openUrl(url).catch((error: unknown) => {
          toastManager.add({
            type: "error",
            title: "The release notes could not be opened",
            description: String(error),
          });
        });
      }}
    >
      Release notes
    </a>
  );
}
