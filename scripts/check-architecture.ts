#!/usr/bin/env bun
import path from "node:path";
import { checkCommentHygiene } from "./checks/comment-hygiene.ts";
import {
  checkBunWorkspaceHygiene,
  checkCrossFeatureComponentImports,
  checkDeepLinkActionContract,
  checkFrontendErrorCodeUsage,
  checkFrontendLayerInversions,
  checkGroupThreadIdLookup,
  checkIpcStrictDispatchContract,
  checkNoCoarseStoreSelector,
  checkNoDeadIpcCatch,
  checkNoDirectIpcInFeatures,
  checkNoHandrolledTypingDots,
  checkNoImmerBulkThreadUpdate,
  checkNoDuplicateSharedUtils,
  checkNoMixedTypesOrConstantsInLogic,
  checkNoRadixAsChild,
  checkNoRawUiEmojis,
  checkNoShadowedGeneratedTypes,
  checkSessionResetStoreCoverage,
  checkStoreImportCycles,
} from "./checks/frontend-hygiene.ts";
import { checkLoggingHygiene } from "./checks/logging-hygiene.ts";
import { checkReNotesCleanRoom } from "./checks/re-notes.ts";
import {
  checkAgentsDocPointers,
  checkCrossPlatformPackageScripts,
  checkGithubYamlHygiene,
} from "./checks/repo-hygiene.ts";
import {
  checkAppPathsBoundary,
  checkCoreEngineAsyncBlockingFs,
  checkDropCallErrorSwallowing,
  checkEventSinkNoDirectWindowQueries,
  checkNoDesktopInCore,
  checkNoFromErrorInDispatch,
  checkNoMixedRustTypesOrConstantsInLogic,
  checkNoDuplicateCommonHelpers,
  checkNoStringErrorClassification,
  checkNoUnpooledStoreOpen,
  checkNoVietnameseInErrorConstructors,
  checkProtocolStoragePurity,
  checkStoreHandleBoundary,
  checkTauriCommandBlockingReads,
  checkTypedTauriCommandErrors,
  checkZaloHostsInEndpointsOnly,
} from "./checks/rust-boundaries.ts";
import type { ArchitectureViolation } from "./checks/shared.ts";

const REPO_ROOT = path.resolve(import.meta.dir, "..");

const ARCHITECTURE_CHECKS: readonly ((repoRoot: string) => ArchitectureViolation[])[] = [
  checkStoreHandleBoundary,
  checkNoUnpooledStoreOpen,
  checkNoDesktopInCore,
  checkProtocolStoragePurity,
  checkTauriCommandBlockingReads,
  checkAppPathsBoundary,
  checkCoreEngineAsyncBlockingFs,
  checkDropCallErrorSwallowing,
  checkEventSinkNoDirectWindowQueries,
  checkZaloHostsInEndpointsOnly,
  checkTypedTauriCommandErrors,
  checkNoStringErrorClassification,
  checkNoVietnameseInErrorConstructors,
  checkNoFromErrorInDispatch,
  checkNoMixedRustTypesOrConstantsInLogic,
  checkNoDuplicateCommonHelpers,
  checkNoMixedRustTypesOrConstantsInLogic,
  checkCrossFeatureComponentImports,
  checkFrontendLayerInversions,
  checkStoreImportCycles,
  checkBunWorkspaceHygiene,
  checkIpcStrictDispatchContract,
  checkNoCoarseStoreSelector,
  checkNoDeadIpcCatch,
  checkDeepLinkActionContract,
  checkGroupThreadIdLookup,
  checkSessionResetStoreCoverage,
  checkNoDirectIpcInFeatures,
  checkNoRadixAsChild,
  checkNoRawUiEmojis,
  checkFrontendErrorCodeUsage,
  checkNoShadowedGeneratedTypes,
  checkNoHandrolledTypingDots,
  checkNoImmerBulkThreadUpdate,
  checkNoDuplicateSharedUtils,
  checkNoMixedTypesOrConstantsInLogic,
  checkGithubYamlHygiene,
  checkCrossPlatformPackageScripts,
  checkAgentsDocPointers,
  checkReNotesCleanRoom,
  checkCommentHygiene,
  checkLoggingHygiene,
];

export function runAllArchitectureChecks(repoRoot: string): ArchitectureViolation[] {
  return ARCHITECTURE_CHECKS.flatMap((check) => check(repoRoot));
}

if (import.meta.main) {
  const violations = runAllArchitectureChecks(REPO_ROOT);
  if (violations.length > 0) {
    console.error(`❌ Architecture guardrails failed (${violations.length} violation(s)):`);
    for (const v of violations) {
      console.error(`  [${v.rule}] ${v.location}: ${v.message}`);
    }
    process.exit(1);
  }
  console.log(`✓ Architecture guardrails passed (${ARCHITECTURE_CHECKS.length} rules verified).`);
}
