import {
  app,
  BrowserWindow,
  safeStorage,
  shell
} from "electron";
import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";

import {
  ExternalApplicationService,
  ExternalTerminalService,
  GitInspectionService,
  RepositoryCommandService,
  RepositoryMutationService,
  RepositoryManagementService,
  RepositoryWorkflowService,
  RepositoryIgnoreService,
  FileHistoryService,
  RepositoryQueryService,
  WorktreeCommandService,
  WorkspaceCollectionService,
  WorkspaceRuntimeService,
} from "@gitnest/application";
import { IPC_EVENTS } from "@gitnest/contracts";
import { GitCliClient, GitCliWorkflowClient, GitCliIgnoreClient, GitCliFileHistoryClient, GitRepositoryManagementAdapter } from "@gitnest/git-cli";
import {
  JsonWorkspaceCollectionStore,
  JsonWorkspaceOperationCollectionStore,
  JsonWorkspaceSnapshotCollectionStore
} from "@gitnest/persistence-json";

import {
  NodeWorkspaceFileSystem,
  NodeWorktreePathPolicy
} from "../adapters/filesystem.adapter";
import { WindowsExternalApplicationAdapter } from "../adapters/external-application.adapter";
import { WindowsExternalTerminalAdapter } from "../adapters/external-terminal.adapter";
import { SafeStorageCredentialVault } from "../adapters/credential-vault.adapter";
import { NodeWorkspaceWatcher } from "../adapters/watcher.adapter";
import { RotatingDiagnosticLogger } from "../adapters/diagnostic-logger.adapter";
import { AiCommitMessageService } from "../ai/ai-commit-message-service";
import { AppSettingsService } from "../settings/app-settings";
import { RepositoryAutoFetchScheduler } from "../git/repository-auto-fetch";
import {
  createDataRegistry,
  type GitNestDataRegistry
} from "../storage/data-registry";
import { JsonWindowStateStore } from "../windows/window-state";
import {
  ApplicationUpdateService,
  detectApplicationUpdateDistribution
} from "../update/application-update-service";

export interface ApplicationServices {
  aiCommitMessages: AiCommitMessageService;
  applicationUpdate: ApplicationUpdateService;
  dataRegistry: GitNestDataRegistry;
  diagnostics: RotatingDiagnosticLogger;
  externalApplication: ExternalApplicationService;
  externalTerminal: ExternalTerminalService;
  gitInspection: GitInspectionService;
  repositoryCommands: RepositoryCommandService;
  repositoryAutoFetch: RepositoryAutoFetchScheduler;
  repositoryMutations: RepositoryMutationService;
  repositoryManagement: RepositoryManagementService;
  repositoryWorkflow: RepositoryWorkflowService;
  repositoryIgnore: RepositoryIgnoreService;
  fileHistory: FileHistoryService;
  repositoryQueries: RepositoryQueryService;
  settings: AppSettingsService;
  worktreeCommands: WorktreeCommandService;
  worktreePaths: NodeWorktreePathPolicy;
  windowState: JsonWindowStateStore;
  workspace: WorkspaceRuntimeService;
}

export function registerServices(): ApplicationServices {
  const gitClient = new GitCliClient();
  const userDataPath = app.getPath("userData");
  const dataRegistry = createDataRegistry(userDataPath);
  const diagnostics = new RotatingDiagnosticLogger(
    dataRegistry.paths.diagnosticLog,
    {
      redactedPaths: [
        app.getPath("home"),
        app.getPath("temp"),
        userDataPath
      ]
    }
  );
  const applicationUpdate = new ApplicationUpdateService({
    currentVersion: app.getVersion(),
    distribution:
      detectApplicationUpdateDistribution(app.isPackaged),
    platform: process.platform,
    architecture: process.arch,
    stateFilePath:
      dataRegistry.paths.applicationUpdateState,
    downloadDirectory:
      dataRegistry.paths.applicationUpdateDownloads,
    launchInstaller: (path) =>
      new Promise<void>((resolvePromise, rejectPromise) => {
        const child = spawn(path, [], {
          detached: true,
          shell: false,
          stdio: "ignore",
          windowsHide: false
        });
        child.once("error", rejectPromise);
        child.once("spawn", () => {
          child.unref();
          resolvePromise();
        });
      }),
    openExternal: (url) => shell.openExternal(url),
    requestQuit: () => {
      setImmediate(() => app.quit());
    },
    onDiagnostic: ({ level, name, context }) => {
      void (
        level === "warning"
          ? diagnostics.warning(name, context)
          : diagnostics.info(name, context)
      ).catch(() => undefined);
    }
  });
  const windowState = new JsonWindowStateStore(
    dataRegistry.paths.windowState
  );
  const credentialVault = new SafeStorageCredentialVault(
    dataRegistry.paths.credentialVault,
    safeStorage
  );
  const settings = new AppSettingsService(
    dataRegistry.paths.appSettings,
    credentialVault
  );
  const workspaceStore = new JsonWorkspaceCollectionStore({
    catalogFilePath: dataRegistry.paths.workspaceCatalog,
    workspaceDirectory: dataRegistry.paths.workspaceDocuments,
    legacyWorkspaceFilePath:
      dataRegistry.paths.defaultWorkspace
  });
  const snapshotStore =
    new JsonWorkspaceSnapshotCollectionStore({
      directoryPath: dataRegistry.paths.repositorySnapshots,
      legacyFilePath:
        dataRegistry.paths.defaultRepositorySnapshots
    });
  const operationStore =
    new JsonWorkspaceOperationCollectionStore({
      directoryPath: dataRegistry.paths.workspaceOperations,
      legacyFilePath:
        dataRegistry.paths.defaultWorkspaceOperations
    });
  const workspace = new WorkspaceRuntimeService(
    new WorkspaceCollectionService(
      gitClient,
      new NodeWorkspaceFileSystem(),
      workspaceStore
    ),
    gitClient,
    snapshotStore,
    new NodeWorkspaceWatcher(),
    {
      operationStore,
      onDiagnostic: ({ level, name, context }) => {
        void (
          level === "warning"
            ? diagnostics.warning(name, context)
            : diagnostics.info(name, context)
        ).catch(() => undefined);
      }
    }
  );
  const worktreePaths = new NodeWorktreePathPolicy();
  const externalTerminalAdapter =
    new WindowsExternalTerminalAdapter({
      gitExecutablePath: async () =>
        (await gitClient.getEnvironment()).executablePath
    });
  const operationStates = new Map<string, string>();
  let operationWorkspaceId: string | undefined;
  workspace.subscribe((state) => {
    for (const window of BrowserWindow.getAllWindows()) {
      if (!window.isDestroyed()) {
        window.webContents.send(
          IPC_EVENTS.workspaceStateChanged,
          state
        );
      }
    }
    if (operationWorkspaceId !== state.workspace.id) {
      operationStates.clear();
      operationWorkspaceId = state.workspace.id;
    }
    // Follow runtime history retention, including every active operation.
    const liveOperationIds = new Set(
      state.operations.map((operation) => operation.id)
    );
    for (const operationId of operationStates.keys()) {
      if (!liveOperationIds.has(operationId)) {
        operationStates.delete(operationId);
      }
    }
    for (const operation of state.operations) {
      if (
        operationStates.get(operation.id) ===
        operation.state
      ) {
        continue;
      }
      operationStates.set(operation.id, operation.state);
      void diagnostics
        .info("workspace.operation-state", {
          operationId: operation.id,
          kind: operation.kind,
          scope: operation.scope,
          state: operation.state,
          targetCount: operation.targetIds.length,
          succeeded: operation.succeeded,
          failed: operation.failed
        })
        .catch(() => undefined);
    }
  });
  applicationUpdate.subscribe((state) => {
    for (const window of BrowserWindow.getAllWindows()) {
      if (!window.isDestroyed()) {
        window.webContents.send(
          IPC_EVENTS.applicationUpdateStateChanged,
          state
        );
      }
    }
  });
  return {
    aiCommitMessages: new AiCommitMessageService(
      settings,
      workspace,
      gitClient
    ),
    applicationUpdate,
    dataRegistry,
    diagnostics,
    externalApplication: new ExternalApplicationService(
      workspace,
      new WindowsExternalApplicationAdapter(
        externalTerminalAdapter
      )
    ),
    externalTerminal: new ExternalTerminalService(
      workspace,
      externalTerminalAdapter
    ),
    gitInspection: new GitInspectionService(gitClient),
    repositoryAutoFetch: new RepositoryAutoFetchScheduler({
      workspace,
      git: gitClient,
      settings,
      onError: error => {
        void diagnostics.warning("repository.auto-fetch-failed", { error })
          .catch(() => undefined);
      }
    }),
    repositoryCommands: new RepositoryCommandService(
      workspace,
      gitClient,
      gitClient,
      {
        idFactory: randomUUID
      }
    ),
    repositoryMutations: new RepositoryMutationService(
      workspace,
      gitClient,
      gitClient
    ),
    repositoryManagement: new RepositoryManagementService(workspace, new GitRepositoryManagementAdapter()),
    repositoryWorkflow: new RepositoryWorkflowService(workspace, new GitCliWorkflowClient(), { idFactory: randomUUID }),
    repositoryIgnore: new RepositoryIgnoreService(workspace, new GitCliIgnoreClient(), { idFactory: randomUUID }),
    fileHistory: new FileHistoryService(workspace, new GitCliFileHistoryClient()),
    repositoryQueries: new RepositoryQueryService(
      workspace,
      gitClient,
      gitClient
    ),
    settings,
    worktreeCommands: new WorktreeCommandService(
      workspace,
      gitClient,
      gitClient,
      gitClient,
      worktreePaths,
      {
        idFactory: randomUUID
      }
    ),
    worktreePaths,
    windowState,
    workspace
  };
}
