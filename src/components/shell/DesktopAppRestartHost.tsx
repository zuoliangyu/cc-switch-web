import { useState } from "react";
import { useTranslation } from "react-i18next";
import { ConfirmDialog } from "@/components/ConfirmDialog";
import {
  dismissDesktopRestartRequest,
  executeDesktopAppRestart,
  setSkipDesktopRestartConfirm,
  useDesktopRestartRequest,
} from "@/utils/desktopRestartToast";

/** 从提示里点「重启应用」、而桌面版正在运行时的确认框。整个应用只挂一处。 */
export function DesktopAppRestartHost() {
  const { t } = useTranslation();
  const request = useDesktopRestartRequest();
  const [pending, setPending] = useState(false);
  const name = request?.displayName ?? "";

  return (
    <ConfirmDialog
      isOpen={request !== null}
      title={t("appPage.desktopApp.confirmRestartTitle", { name })}
      message={t("appPage.desktopApp.confirmRestartMessage", { name })}
      confirmText={t("appPage.desktopApp.confirmRestart")}
      checkboxLabel={t("appPage.desktopApp.dontAskAgain")}
      pending={pending}
      onConfirm={async (skipNextTime) => {
        if (!request || pending) return;
        if (skipNextTime) setSkipDesktopRestartConfirm(true);
        setPending(true);
        try {
          await executeDesktopAppRestart({ ...request, t });
        } finally {
          setPending(false);
          dismissDesktopRestartRequest();
        }
      }}
      onCancel={dismissDesktopRestartRequest}
    />
  );
}
