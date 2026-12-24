// ./src/components/native/useCopy.ts
/** "Copy name" and "Copy path" from a menu: puts the text on the clipboard and says so (or says it could not, and what to do instead). */
import { useCallback } from "react";
import { t } from "../../i18n";
import { copyText } from "../../views/games/copyText";
import { useToast } from "../kit";

export function useCopy(): (text: string) => void {
  const toast = useToast();
  return useCallback(
    (text: string) => {
      void copyText(text).then((done) => toast.push({ tone: done ? "neutral" : "danger", text: t(done ? "native.copy.done" : "native.copy.failed"), ttl: 3000 }));
    },
    [toast],
  );
}
