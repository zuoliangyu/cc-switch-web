import { settingsApi, type AppId } from "@/lib/api";
import { isAppManaged } from "@/config/appConfig";
import { APP_IDS } from "@/config/appSpecs";
import {
  FEATURE_IDS,
  isFeatureSwitchedOn,
  type FeatureId,
} from "@/config/features";
import type { Settings } from "@/types";

/** 教程里选的：管哪些应用、关掉哪些功能 */
export interface SetupChoices {
  apps: AppId[];
  disabledFeatures: FeatureId[];
}

type ScopeSettings = Pick<Settings, "managedApps" | "disabledFeatures">;

function changesFrom(settings: ScopeSettings, choices: SetupChoices) {
  const apps = APP_IDS.filter(
    (app) => isAppManaged(settings, app) !== choices.apps.includes(app),
  );
  const features = FEATURE_IDS.filter(
    (id) =>
      isFeatureSwitchedOn(settings, id) ===
      choices.disabledFeatures.includes(id),
  );
  return {
    appsOn: apps.filter((app) => choices.apps.includes(app)),
    appsOff: apps.filter((app) => !choices.apps.includes(app)),
    featuresOn: features.filter((id) => !choices.disabledFeatures.includes(id)),
    featuresOff: features.filter((id) => choices.disabledFeatures.includes(id)),
  };
}

/** 现在的设置，写成教程里的选择 */
export function currentChoices(settings: ScopeSettings): SetupChoices {
  return {
    apps: APP_IDS.filter((app) => isAppManaged(settings, app)),
    disabledFeatures: FEATURE_IDS.filter(
      (id) => !isFeatureSwitchedOn(settings, id),
    ),
  };
}

/**
 * 按差异逐项保存教程里选的，和应用页、设置里的开关走同样的命令。全新安装走
 * `settingsApi.completeInitialSetup`（后端一次写下，再按这个范围导入），只有它答
 * `useSwitches`、或者手动重看教程时才用这里。
 *
 * 先关功能、最后开功能：启用应用时不会写进马上要关掉的功能，开功能时也只写给留下的应用。
 * 应用先启用再停用：中途也至少留着一个。
 */
export async function applySetupChoices(
  settings: ScopeSettings,
  choices: SetupChoices,
): Promise<void> {
  const changes = changesFrom(settings, choices);
  for (const id of changes.featuresOff) {
    await settingsApi.setFeatureEnabled(id, false);
  }
  for (const app of changes.appsOn) await settingsApi.setAppManaged(app, true);
  for (const app of changes.appsOff) {
    await settingsApi.setAppManaged(app, false);
  }
  for (const id of changes.featuresOn) {
    await settingsApi.setFeatureEnabled(id, true);
  }
}
