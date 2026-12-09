import { describe, expect, it, vi } from "vitest";

import {
  GitError,
  type GitClient,
  type GitEnvironment,
  type GitReadOptions,
  type InspectRepositoryOptions,
  type ReadRepositorySnapshotOptions,
  type RepositoryInspection,
  type RepositorySnapshot
} from "@gitnest/git-core";
import {
  WorkspaceError,
  listWorkspaceTargets,
  type RepositorySnapshotStore,
  type RepositoryStatusSnapshot,
  type RepositoryTarget,
  type Workspace,
  type WorkspaceWatchEvent,
  type WorkspaceWatchHandle,
  type WorkspaceWatcher,
  type WorkspaceWatchRegistration
} from "@gitnest/workspace-core";

import {
  WorkspaceRuntimeService,
  type WorkspaceConfigurationService,
  type WorkspaceOperation,
  type WorkspaceOperationStore,
  type WorkspaceRefreshDiagnostic,
  type WorkspaceRuntimeState
} from "./workspace-runtime-service";
import { WorkspaceRefreshScheduler } from "./workspace-refresh-scheduler";

describe("WorkspaceRuntimeService", () => {
  it.each(["queued", "completed"])("does not register a newly created directory after its Workspace switch is %s", async (switchState) => {
    const first = { ...createWorkspace(1), id: "workspace-original" };
    const second = { ...createWorkspace(1), id: "workspace-other" };
    const configuration = Object.assign(new SwitchingConfiguration([first, second]), {
      addDirectory: vi.fn(async () => ({ workspace: await configuration.getCurrent(), duplicate: false }))
    });
    const runtime = new WorkspaceRuntimeService(
      configuration, new TrackingGitClient(), new MemorySnapshotStore(), new FakeWatcher(),
      { autoRefresh: false, selectedTargetPollingIntervalMs: 0 }
    );
    try {
      await runtime.getState();
      const switching = runtime.switchWorkspace(second.id);
      if (switchState === "completed") await switching;
      await expect(runtime.addDirectory({
        path: "D:\\new-repository", expectedWorkspaceId: first.id
      })).rejects.toMatchObject({ code: "INVALID_REQUEST" });
      await switching;
      expect(configuration.addDirectory).not.toHaveBeenCalled();
      expect((await runtime.getCurrent()).id).toBe(second.id);
    } finally { await runtime.dispose(); }
  });

  it("accepts the matching Workspace binding and preserves legacy directory registration", async () => {
    const workspace = { ...createWorkspace(1), id: "workspace-original" };
    const configuration = Object.assign(new SwitchingConfiguration([workspace]), {
      addDirectory: vi.fn(async () => ({ workspace, duplicate: true }))
    });
    const runtime = new WorkspaceRuntimeService(
      configuration, new TrackingGitClient(), new MemorySnapshotStore(), new FakeWatcher(),
      { autoRefresh: false, selectedTargetPollingIntervalMs: 0 }
    );
    try {
      await expect(runtime.addDirectory({
        path: "D:\\new-repository", expectedWorkspaceId: workspace.id
      })).resolves.toMatchObject({ workspace: { id: workspace.id }, duplicate: true });
      await expect(runtime.addDirectory({ path: "D:\\legacy-repository" }))
        .resolves.toMatchObject({ workspace: { id: workspace.id } });
      expect(configuration.addDirectory.mock.calls).toEqual([
        [{ path: "D:\\new-repository", expectedWorkspaceId: workspace.id }],
        [{ path: "D:\\legacy-repository" }]
      ]);
    } finally { await runtime.dispose(); }
  });

  it("publishes persisted group preferences without rebuilding unchanged refresh targets or listing workspaces", async () => {
    let workspace = createWorkspace(96);
    const listWorkspaces = vi.fn(async () => [{
      id: workspace.id,
      name: workspace.name,
      updatedAt: workspace.updatedAt
    }]);
    const persist = vi.fn(async (input: { groupId: string; collapsed: boolean }) => {
      workspace = {
        ...workspace,
        groups: workspace.groups.map((group) =>
          group.id === input.groupId ? { ...group, collapsed: input.collapsed } : group
        ),
        updatedAt: "2026-10-06T00:00:00.000Z"
      };
      return workspace;
    });
    const configuration: WorkspaceConfigurationService = {
      getCurrent: async () => workspace,
      listWorkspaces,
      rescan: async () => workspace,
      excludeRepository: async () => workspace,
      setGroupCollapsed: persist,
      selectTarget: async () => workspace
    };
    const gitClient = new TrackingGitClient();
    const runtime = new WorkspaceRuntimeService(
      configuration,
      gitClient,
      new MemorySnapshotStore([createCachedSnapshot(workspace.selectedTarget as RepositoryTarget)]),
      new FakeWatcher(),
      { autoRefresh: false, selectedTargetPollingIntervalMs: 0 }
    );
    const published = vi.fn();
    const unsubscribe = runtime.subscribe(published);
    const updateTargets = vi.spyOn(WorkspaceRefreshScheduler.prototype, "updateWorkspace");
    try {
      const initial = await runtime.getState();
      expect(initial.snapshots).toHaveLength(1);
      updateTargets.mockClear();
      listWorkspaces.mockClear();
      published.mockClear();

      const collapsed = await runtime.setGroupCollapsed({ groupId: "group", collapsed: true });
      expect(collapsed.groups[0]?.collapsed).toBe(true);
      expect(persist).toHaveBeenCalledOnce();
      expect(listWorkspaces).not.toHaveBeenCalled();
      expect(updateTargets).not.toHaveBeenCalled();
      expect(gitClient.calls).toEqual([]);
      expect(published).toHaveBeenCalledOnce();
      const state = published.mock.calls[0]?.[0] as WorkspaceRuntimeState;
      expect(state.snapshots).toEqual(initial.snapshots);
      expect(state.workspaces[0]?.updatedAt).toBe(workspace.updatedAt);

      const expanded = await runtime.setGroupCollapsed({ groupId: "group", collapsed: false });
      expect(expanded.groups[0]?.collapsed).toBe(false);
      expect(persist).toHaveBeenCalledTimes(2);
      expect(updateTargets).not.toHaveBeenCalled();
    } finally {
      updateTargets.mockRestore();
      unsubscribe();
      await runtime.dispose();
    }
  });

  it("re-reads current topology before publishing a group preference and reconciles removed targets", async () => {
    let workspace = createWorkspace(2);
    const configuration: WorkspaceConfigurationService = {
      getCurrent: async () => workspace,
      rescan: async () => workspace,
      excludeRepository: async () => workspace,
      selectTarget: async () => workspace,
      setGroupCollapsed: async () => {
        const persisted = {
          ...workspace,
          groups: workspace.groups.map((group) => ({ ...group, collapsed: true }))
        };
        // A background rescan can finish after persistence, before publication.
        workspace = {
          ...persisted,
          groups: persisted.groups.map((group) => ({ ...group, targets: group.targets.slice(1) })),
          repositories: persisted.repositories.slice(1),
          worktrees: persisted.worktrees.slice(1),
          selectedTarget: persisted.groups[0]?.targets[1] as RepositoryTarget,
          updatedAt: "2026-10-06T00:00:01.000Z"
        };
        return persisted;
      }
    };
    const runtime = new WorkspaceRuntimeService(
      configuration,
      new TrackingGitClient(),
      new MemorySnapshotStore([createCachedSnapshot(workspace.selectedTarget as RepositoryTarget)]),
      new FakeWatcher(),
      { autoRefresh: false, selectedTargetPollingIntervalMs: 0 }
    );
    const updateTargets = vi.spyOn(WorkspaceRefreshScheduler.prototype, "updateWorkspace");
    try {
      expect((await runtime.getState()).snapshots).toHaveLength(1);
      updateTargets.mockClear();
      const published = await runtime.setGroupCollapsed({ groupId: "group", collapsed: true });
      expect(published).toEqual(workspace);
      expect(published.repositories).toHaveLength(1);
      expect(updateTargets).toHaveBeenCalledOnce();
      expect((await runtime.getState()).snapshots).toEqual([]);
    } finally {
      updateTargets.mockRestore();
      await runtime.dispose();
    }
  });

  it("discards queued snapshot publications and late reads after switching workspaces", async () => {
    vi.useFakeTimers();
    const first = createWorkspace(3);
    const second = { ...createWorkspace(1), id: "workspace-second" };
    let releaseSecond!: () => void;
    let releaseLast!: () => void;
    const middle = new Promise<void>((resolve) => { releaseSecond = resolve; });
    const last = new Promise<void>((resolve) => { releaseLast = resolve; });
    const runtime = new WorkspaceRuntimeService(
      new SwitchingConfiguration([first, second]),
      new TrackingGitClient(async (index) => {
        if (index === 1) {
          await middle;
        }
        if (index === 2) {
          await last;
        }
      }),
      new MemorySnapshotStore(),
      new FakeWatcher(),
      { autoRefresh: false, selectedTargetPollingIntervalMs: 0 }
    );
    const states: WorkspaceRuntimeState[] = [];
    const unsubscribe = runtime.subscribe((state) => { states.push(state); });
    try {
      await runtime.getState();
      await runtime.requestWorkspaceRefresh("startup");
      await vi.advanceTimersByTimeAsync(26);
      releaseSecond();
      await vi.advanceTimersByTimeAsync(25);

      await runtime.switchWorkspace(second.id);
      states.length = 0;
      await vi.advanceTimersByTimeAsync(100);
      expect(states).toEqual([]);
      releaseLast();
      await vi.advanceTimersByTimeAsync(25);
      expect(states).toEqual([]);
      expect((await runtime.getState()).workspace.id).toBe(second.id);
    } finally {
      releaseSecond();
      releaseLast();
      await vi.advanceTimersByTimeAsync(25);
      unsubscribe();
      await runtime.dispose();
      vi.useRealTimers();
    }
  });

  it("publishes completed startup snapshots while an unrelated repository is still reading", async () => {
    vi.useFakeTimers();
    let releaseLast!: () => void;
    const last = new Promise<void>((resolve) => { releaseLast = resolve; });
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(createWorkspace(2)),
      new TrackingGitClient(async (index) => {
        if (index === 1) {
          await last;
        }
      }),
      new MemorySnapshotStore(),
      new FakeWatcher(),
      { autoRefresh: false, selectedTargetPollingIntervalMs: 0 }
    );
    let latest: WorkspaceRuntimeState | undefined;
    const unsubscribe = runtime.subscribe((state) => { latest = state; });
    try {
      await runtime.getState();
      await runtime.requestWorkspaceRefresh("startup");
      await vi.advanceTimersByTimeAsync(26);
      expect(latest?.snapshots.filter((snapshot) => !snapshot.refreshPending)).toHaveLength(1);
      expect(latest?.operations).toEqual([]);

      releaseLast();
      await vi.advanceTimersByTimeAsync(25);
      expect(latest?.snapshots.filter((snapshot) => !snapshot.refreshPending)).toHaveLength(2);
    } finally {
      releaseLast();
      await vi.advanceTimersByTimeAsync(25);
      unsubscribe();
      await runtime.dispose();
      vi.useRealTimers();
    }
  });

  it.each([[false, false], [true, false], [false, true]])(
    "publishes a coalesced completion within the progress window while another repository is blocked (failure=%s, clockRollback=%s)",
    async (failSecond, clockRollback) => {
      vi.useFakeTimers();
      let releaseSecond!: () => void;
      let releaseLast!: () => void;
      const second = new Promise<void>((resolve) => { releaseSecond = resolve; });
      const last = new Promise<void>((resolve) => { releaseLast = resolve; });
      const git = new TrackingGitClient(async (index) => {
        if (index === 1) {
          await second;
          if (failSecond) {
            throw new Error("Second repository failed.");
          }
        }
        if (index === 2) {
          await last;
        }
      });
      const runtime = new WorkspaceRuntimeService(
        new FakeConfiguration(createWorkspace(3)),
        git,
        new MemorySnapshotStore(),
        new FakeWatcher(),
        { autoRefresh: false, selectedTargetPollingIntervalMs: 0 }
      );
      let latest: WorkspaceRuntimeState | undefined;
      const unsubscribe = runtime.subscribe((state) => { latest = state; });
      try {
        await runtime.getState();
        await runtime.requestWorkspaceRefresh("manual");
        await vi.advanceTimersByTimeAsync(25);
        expect(latest?.operations[0]?.succeeded).toBe(1);

        if (clockRollback) {
          vi.setSystemTime(Date.now() - 60_000);
        }
        releaseSecond();
        await vi.advanceTimersByTimeAsync(25);
        expect(latest?.snapshots.filter((snapshot) => !snapshot.refreshPending)).toHaveLength(1);
        await vi.advanceTimersByTimeAsync(clockRollback ? 99 : 74);
        expect(latest?.operations[0]?.succeeded).toBe(1);
        await vi.advanceTimersByTimeAsync(1);

        expect(latest?.operations[0]).toMatchObject({
          state: "running",
          succeeded: failSecond ? 1 : 2,
          failed: failSecond ? 1 : 0
        });
        expect(latest?.snapshots.filter((snapshot) => !snapshot.refreshPending)).toHaveLength(2);
        expect(git.active).toBe(1);

        releaseLast();
        await vi.advanceTimersByTimeAsync(25);
        expect(latest?.operations[0]).toMatchObject({
          state: failSecond ? "failed" : "succeeded",
          progress: 1,
          succeeded: failSecond ? 2 : 3,
          failed: failSecond ? 1 : 0
        });
        const finished = latest;
        await vi.advanceTimersByTimeAsync(100);
        expect(latest).toBe(finished);
      } finally {
        releaseSecond();
        releaseLast();
        await vi.advanceTimersByTimeAsync(25);
        unsubscribe();
        await runtime.dispose();
        vi.useRealTimers();
      }
    }
  );

  it.each([[false, false], [true, false], [false, true]])(
    "publishes exact progress counts while coalescing bursts (failure=%s, periodic=%s)",
    async (failOne, periodic) => {
      const workspace = createWorkspace(12);
      const runtime = new WorkspaceRuntimeService(
        new FakeConfiguration(workspace),
        new TrackingGitClient(async (index) => {
          if (failOne && index === 3) {
            throw new Error("One repository is unavailable.");
          }
        }),
        new MemorySnapshotStore(),
        new FakeWatcher(),
        { autoRefresh: false, selectedTargetPollingIntervalMs: 0 }
      );
      const progressCounts = new Set<number>();
      let elapsed = 100_000;
      const unsubscribe = runtime.subscribe((state) => {
        const scan = state.operations.find((operation) =>
          operation.kind === "scan" &&
          operation.message.startsWith("正在刷新仓库状态：")
        );
        if (scan) {
          progressCounts.add(scan.succeeded + scan.failed);
          if (periodic) {
            elapsed += 100;
          }
        }
      });
      // Keep all completions in one progress window without timing assertions.
      const now = vi.spyOn(Date, "now").mockImplementation(() => elapsed);
      try {
        await runtime.getState();
        const finished = waitForEmittedState(runtime, (state) =>
          state.operations.some((operation) =>
            operation.kind === "scan" &&
            operation.state === (failOne ? "failed" : "succeeded")
          )
        );
        await runtime.requestWorkspaceRefresh("manual");
        const state = await finished;
        expect([...progressCounts]).toEqual(
          periodic ? Array.from({ length: 12 }, (_, index) => index + 1) : [1, 12]
        );
        expect(state.snapshots).toHaveLength(12);
        expect(state.operations[0]).toMatchObject({
          progress: 1,
          succeeded: failOne ? 11 : 12,
          failed: failOne ? 1 : 0
        });
      } finally {
        now.mockRestore();
        unsubscribe();
        await runtime.dispose();
      }
    }
  );

  it.each([
    ["stage", "write-first"],
    ["fetch", "write-first"],
    ["stage", "switch-first"],
    ["fetch", "switch-first"]
  ] as const)(
    "keeps %s admission in its original Workspace (%s)",
    async (kind, order) => {
      const first = createWorkspace(1);
      first.id = "workspace-before";
      const second = { ...structuredClone(first), id: "workspace-after" };
      const runtime = new WorkspaceRuntimeService(
        new SwitchingConfiguration([first, second]),
        new TrackingGitClient(),
        new WorkspaceScopedMemorySnapshotStore({}),
        new FakeWatcher(),
        { autoRefresh: false }
      );
      let actionWorkspace: string | undefined;
      try {
        await runtime.getState();
        const action = async () => {
          actionWorkspace = (await runtime.getCurrent()).id;
        };
        const startMutation = () => kind === "stage"
          ? runtime.runWorktreeMutation(first.selectedTarget!, kind, action)
          : runtime.queueRepositoryOperation(first.selectedTarget!, kind, action, {
              expectedWorkspaceId: first.id
            });
        const switchingFirst = order === "switch-first"
          ? runtime.switchWorkspace(second.id) : undefined;
        const mutation = startMutation();
        const switching = switchingFirst ?? runtime.switchWorkspace(second.id);
        const outcomes = await Promise.allSettled([mutation, switching]);
        await vi.waitFor(async () => {
          const state = await runtime.getState();
          expect(state.operations.every((operation) =>
            ["succeeded", "failed", "cancelled"].includes(operation.state)
          )).toBe(true);
        });
        expect(actionWorkspace === undefined || actionWorkspace === first.id).toBe(true);
        expect(outcomes.filter((outcome) => outcome.status === "rejected")).toHaveLength(1);
        const beforeRetry = await runtime.getState();
        if (outcomes[0]!.status === "fulfilled") {
          expect(beforeRetry.workspace.id).toBe(first.id);
          expect(beforeRetry.operations).toHaveLength(1);
          expect(beforeRetry.operations[0]!.state).toBe("succeeded");
          await runtime.switchWorkspace(second.id);
        }
        await runtime.runWorktreeMutation(second.selectedTarget!, "stage", async () => undefined);
        const retried = await runtime.getState();
        expect(retried.workspace.id).toBe(second.id);
        expect(retried.operations).toHaveLength(1);
        expect(retried.operations[0]!.state).toBe("succeeded");
      } finally {
        await runtime.dispose();
      }
    }
  );

  it("cancels running and queued repository operations before shutdown finishes", async () => {
    const workspace = createWorkspace(1);
    const target = workspace.selectedTarget as RepositoryTarget;
    const operationStore = new MemoryOperationStore();
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      new FakeWatcher(),
      { autoRefresh: false, operationStore }
    );
    let activeSignal: AbortSignal | undefined;
    let release!: () => void;
    let queuedActionStarted = false;
    await runtime.getState();
    const running = await runtime.queueRepositoryOperation(
      target, "push", async (_path, signal) => {
        activeSignal = signal;
        await new Promise<void>((resolve, reject) => {
          release = resolve;
          signal.addEventListener("abort", () => reject(
            new GitError("COMMAND_CANCELLED", "Shutdown cancelled push.")
          ), { once: true });
        });
      }
    );
    await vi.waitFor(() => expect(activeSignal).toBeDefined());
    const queued = await runtime.queueRepositoryOperation(
      target, "fetch", async () => { queuedActionStarted = true; }
    );
    let abortedAtShutdown = false;
    let persistedAtShutdown: WorkspaceOperation[] = [];
    try {
      await runtime.dispose();
      abortedAtShutdown = activeSignal!.aborted;
      persistedAtShutdown = structuredClone(operationStore.saved);
    } finally {
      release();
      await new Promise<void>((resolve) => setImmediate(resolve));
    }
    expect(abortedAtShutdown).toBe(true);
    expect(queuedActionStarted).toBe(false);
    for (const id of [running.operationId, queued.operationId]) {
      expect(persistedAtShutdown.find((operation) => operation.id === id))
        .toMatchObject({ state: "cancelled" });
    }
  });

  it("waits for a non-cancellable Git mutation before completing shutdown", async () => {
    const workspace = createWorkspace(1);
    const target = workspace.selectedTarget as RepositoryTarget;
    const operationStore = new MemoryOperationStore();
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      new FakeWatcher(),
      { autoRefresh: false, operationStore }
    );
    await runtime.getState();
    let release!: () => void;
    let entered = false;
    const mutation = runtime.runWorktreeMutation(target, "commit", async () => {
      entered = true;
      await new Promise<void>((resolve) => { release = resolve; });
    });
    await vi.waitFor(() => expect(entered).toBe(true));
    let shutdownCompleted = false;
    const shutdown = runtime.dispose().then(() => { shutdownCompleted = true; });
    let completedWhileGitBlocked: boolean;
    try {
      await new Promise((resolve) => setTimeout(resolve, 20));
      completedWhileGitBlocked = shutdownCompleted;
    } finally {
      release();
      await mutation;
      await shutdown;
    }
    expect(completedWhileGitBlocked).toBe(false);
    expect(operationStore.saved.find((operation) => operation.kind === "commit"))
      .toMatchObject({ state: "succeeded" });
  });

  it("rejects new repository writes after shutdown", async () => {
    const workspace = createWorkspace(1);
    const target = workspace.selectedTarget as RepositoryTarget;
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      new FakeWatcher(),
      { autoRefresh: false }
    );
    await runtime.getState();
    await runtime.dispose();
    let writes = 0;
    await expect(runtime.runWorktreeMutation(target, "stage", async () => {
      writes += 1;
    })).rejects.toMatchObject({ code: "INVALID_REQUEST" });
    expect(writes).toBe(0);
  });

  it("reuses watcher routing across event bursts without rescanning workspace records", async () => {
    const workspace = createWorkspace(96);
    const watcher = new FakeWatcher();
    const request = vi
      .spyOn(WorkspaceRefreshScheduler.prototype, "request")
      .mockImplementation(() => undefined);
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      watcher,
      {
        autoRefresh: false,
        watcherRegistrationLimit: 200,
        selectedTargetPollingIntervalMs: 0
      }
    );
    try {
      await runtime.getState();
      await runtime.rescan();
      await waitForState(
        runtime,
        (state) => state.monitor.mode === "watching"
      );
      const current = await runtime.getCurrent();
      const repositoryFind = vi.spyOn(current.repositories, "find");
      const worktreeFind = vi.spyOn(current.worktrees, "find");
      const groupScan = vi.spyOn(current.groups, "flatMap");
      const target = listWorkspaceTargets(current)[95] as RepositoryTarget;
      groupScan.mockClear();
      request.mockClear();
      for (let index = 0; index < 500; index += 1) {
        watcher.emitPath("C:\\root\\repository-95\\src\\app.ts", target);
      }

      expect(repositoryFind).not.toHaveBeenCalled();
      expect(worktreeFind).not.toHaveBeenCalled();
      expect(groupScan).not.toHaveBeenCalled();
      expect(request).toHaveBeenCalledTimes(500);
      expect(request).toHaveBeenLastCalledWith([target], "watcher", false);
    } finally {
      await runtime.dispose();
      request.mockRestore();
    }
  });

  it("retries a failed initialization while sharing the concurrent retry", async () => {
    const workspace = createWorkspace(1);
    const configuration =
      new FailingOnceConfiguration(workspace);
    const runtime = new WorkspaceRuntimeService(
      configuration,
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      new FakeWatcher(),
      { autoRefresh: false }
    );

    try {
      await expect(runtime.getState()).rejects.toThrow(
        "Configuration is temporarily unavailable."
      );

      const [state, current] = await Promise.all([
        runtime.getState(),
        runtime.getCurrent()
      ]);

      expect(state.workspace.id).toBe(workspace.id);
      expect(current.id).toBe(workspace.id);
      expect(configuration.getCurrentCalls).toBe(2);
    } finally {
      await runtime.dispose();
    }
  });

  it("shows cached snapshots first, caps Git reads at four, merges duplicate requests, and debounces watcher events", async () => {
    const workspace = createWorkspace(6);
    const configuration = new FakeConfiguration(workspace);
    const gitClient = new TrackingGitClient();
    const snapshotStore = new MemorySnapshotStore([
      createCachedSnapshot(workspace.selectedTarget as RepositoryTarget)
    ]);
    const watcher = new FakeWatcher();
    const runtime = new WorkspaceRuntimeService(
      configuration,
      gitClient,
      snapshotStore,
      watcher,
      {
        autoRefresh: false,
        concurrency: 4,
        currentTargetDebounceMs: 5,
        backgroundTargetDebounceMs: 10,
        pollingIntervalMs: 60_000,
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );

    const cachedState = await runtime.getState();
    expect(cachedState.snapshots).toEqual([
      expect.objectContaining({
        stale: true,
        refreshPending: false
      })
    ]);
    const unsubscribeThrowingListener = runtime.subscribe(() => {
      throw new Error("Renderer closed.");
    });

    const first = await runtime.requestWorkspaceRefresh("manual");
    const second = await runtime.requestWorkspaceRefresh("manual");
    expect(second.operationId).toBe(first.operationId);

    await waitForState(
      runtime,
      (state) =>
        state.monitor.mode === "watching" &&
        state.operations.some(
          (operation) =>
            operation.kind === "scan" &&
            operation.state === "running"
        )
    );

    const selected = workspace.selectedTarget as RepositoryTarget;
    watcher.emit(selected);
    watcher.emit(selected);

    const completed = await waitForState(
      runtime,
      (state) =>
        state.snapshots.length === 6 &&
        state.snapshots.every(
          (snapshot) =>
            !snapshot.stale && !snapshot.refreshPending
        ) &&
        state.operations.some(
          (operation) =>
            operation.kind === "scan" &&
            operation.state === "succeeded"
        )
    );

    expect(completed.snapshots).toHaveLength(6);
    expect(gitClient.maxActive).toBeLessThanOrEqual(4);
    expect(gitClient.calls).toHaveLength(7);
    expect(new Set(gitClient.priorities)).toEqual(
      new Set(["background"])
    );
    expect(snapshotStore.saved).toHaveLength(6);
    expect(
      completed.operations.filter(
        (operation) => operation.kind === "status"
      )
    ).toHaveLength(0);

    unsubscribeThrowingListener();
    await runtime.dispose();
  });

  it("switches one active Workspace at a time and restores isolated snapshots and operation history", async () => {
    const first = createWorkspace(1);
    first.id = "workspace_first";
    first.name = "First Workspace";
    const second = structuredClone(first);
    second.id = "workspace_second";
    second.name = "Second Workspace";
    second.path = "C:\\second";
    second.canonicalPath = "c:\\second";
    second.worktrees[0] = {
      ...(second.worktrees[0] as Workspace["worktrees"][number]),
      path: "C:\\second\\repository-0",
      canonicalPath: "c:\\second\\repository-0",
      head: "second-head"
    };
    const target = first.selectedTarget as RepositoryTarget;
    const snapshotStore =
      new WorkspaceScopedMemorySnapshotStore({
        workspace_first: [
          {
            ...createCachedSnapshot(target),
            head: "first-cache"
          }
        ],
        workspace_second: [
          {
            ...createCachedSnapshot(target),
            head: "second-cache"
          }
        ]
      });
    const operationStore =
      new WorkspaceScopedMemoryOperationStore({
        workspace_first: [
          completedOperation("operation_first")
        ],
        workspace_second: [
          completedOperation("operation_second")
        ]
      });
    const watcher = new FakeWatcher();
    const runtime = new WorkspaceRuntimeService(
      new SwitchingConfiguration([first, second]),
      new TrackingGitClient(),
      snapshotStore,
      watcher,
      {
        autoRefresh: false,
        operationStore
      }
    );

    const initial = await runtime.getState();
    expect(initial.workspaces.map(({ id }) => id)).toEqual([
      "workspace_first",
      "workspace_second"
    ]);
    expect(initial.snapshots[0]?.head).toBe("first-cache");
    expect(initial.operations[0]?.id).toBe("operation_first");

    const switched = await runtime.switchWorkspace(
      "workspace_second"
    );
    expect(switched.workspace.id).toBe("workspace_second");
    expect(switched.snapshots[0]?.head).toBe("second-cache");
    expect(switched.operations[0]?.id).toBe(
      "operation_second"
    );
    expect(
      watcher.registrations.map(({ path }) => path)
    ).toContain("C:\\second\\repository-0");

    const restored = await runtime.switchWorkspace(
      "workspace_first"
    );
    expect(restored.snapshots[0]?.head).toBe("first-cache");
    expect(restored.operations[0]?.id).toBe(
      "operation_first"
    );
    await runtime.dispose();
  });

  it("stops automatic Fetch and waits for its process to exit before switching Workspace", async () => {
    const first = createWorkspace(1);
    first.id = "workspace-first";
    const second = { ...structuredClone(first), id: "workspace-second" };
    const configuration = new SwitchingConfiguration([first, second]);
    const switchWorkspace = vi.spyOn(configuration, "switchWorkspace");
    const operationStore = new WorkspaceScopedMemoryOperationStore({});
    const runtime = new WorkspaceRuntimeService(
      configuration,
      new TrackingGitClient(),
      new WorkspaceScopedMemorySnapshotStore({}),
      new FakeWatcher(),
      { autoRefresh: false, operationStore }
    );
    let releaseProcess!: () => void;
    const processExit = new Promise<void>(resolve => { releaseProcess = resolve; });
    let markStopped!: () => void;
    const stopRequested = new Promise<void>(resolve => { markStopped = resolve; });
    let fetchSignal: AbortSignal | undefined;
    let switching: Promise<WorkspaceRuntimeState> | undefined;

    try {
      await runtime.getState();
      const fetch = await runtime.queueRepositoryOperation(
        first.selectedTarget!,
        "fetch",
        async (_path, signal) => {
          fetchSignal = signal;
          signal.addEventListener("abort", markStopped, { once: true });
          await processExit;
          if (signal.aborted) {
            throw new GitError("COMMAND_CANCELLED", "自动 Fetch 已停止。");
          }
        },
        { background: true }
      );
      await waitForCondition(() => fetchSignal !== undefined);
      switching = runtime.switchWorkspace(second.id);
      await resolveWithin(Promise.race([stopRequested, switching]), 500);

      expect(fetchSignal?.aborted).toBe(true);
      expect(switchWorkspace).not.toHaveBeenCalled();
      expect((await runtime.getCurrent()).id).toBe(first.id);

      releaseProcess();
      const switched = await resolveWithin(switching, 500);
      expect(switched.workspace.id).toBe(second.id);
      expect(switched.operations).toEqual([]);
      expect(await operationStore.load(first.id)).toContainEqual(
        expect.objectContaining({
          id: fetch.operationId,
          background: true,
          state: "cancelled"
        })
      );
    } finally {
      releaseProcess();
      await switching?.catch(() => undefined);
      await runtime.dispose();
    }
  });

  it("cancels queued automatic Fetch without waiting for superseded reads or releasing the next Workspace's Fetch", async () => {
    const first = createWorkspace(1);
    first.id = "workspace-first";
    const second = { ...structuredClone(first), id: "workspace-second" };
    const readGate = new DeferredGate();
    const git = new TrackingGitClient(() => readGate.wait());
    const runtime = new WorkspaceRuntimeService(
      new SwitchingConfiguration([first, second]),
      git,
      new WorkspaceScopedMemorySnapshotStore({}),
      new FakeWatcher(),
      {
        autoRefresh: false,
        operationStore: new WorkspaceScopedMemoryOperationStore({}),
        clock: () => "2026-11-11T04:00:00.000Z"
      }
    );
    let queuedFetchStarted = false;
    let nextFetchSignal: AbortSignal | undefined;
    let releaseNextFetch!: () => void;
    const nextFetchExit = new Promise<void>(resolve => { releaseNextFetch = resolve; });

    try {
      await runtime.getState();
      await runtime.rescan();
      await readGate.started;
      const queued = await runtime.queueRepositoryOperation(
        first.selectedTarget!,
        "fetch",
        async () => { queuedFetchStarted = true; },
        { background: true }
      );
      expect((await runtime.getState()).operations[0]?.state).toBe("queued");

      const switched = await resolveWithin(runtime.switchWorkspace(second.id), 500);
      expect(switched.workspace.id).toBe(second.id);
      expect(switched.operations).toEqual([]);
      expect(queuedFetchStarted).toBe(false);

      const next = await runtime.queueRepositoryOperation(
        second.selectedTarget!,
        "fetch",
        async (_path, signal) => {
          nextFetchSignal = signal;
          signal.addEventListener("abort", releaseNextFetch, { once: true });
          await nextFetchExit;
          if (signal.aborted) {
            throw new GitError("COMMAND_CANCELLED", "自动 Fetch 已停止。");
          }
        },
        { background: true }
      );
      expect(next.operationId).toBe(queued.operationId);
      await waitForCondition(() => nextFetchSignal !== undefined);

      readGate.release();
      await waitForCondition(() => git.active === 0);
      const restored = await resolveWithin(runtime.switchWorkspace(first.id), 500);
      expect(restored.workspace.id).toBe(first.id);
      expect(nextFetchSignal?.aborted).toBe(true);
      expect(restored.snapshots.every(snapshot => snapshot.stale)).toBe(true);
      expect(restored.operations[0]).toMatchObject({
        id: queued.operationId,
        state: "cancelled"
      });
    } finally {
      readGate.release();
      releaseNextFetch();
      await runtime.dispose();
    }
  });

  it.each(["getCurrent", "getState"] as const)(
    "unblocks automatic Fetch's %s read that is already waiting on a queued Workspace switch",
    async readMethod => {
      const first = createWorkspace(1);
      first.id = "workspace-first";
      const second = { ...structuredClone(first), id: "workspace-second" };
      const configuration = new SwitchingConfiguration([first, second]);
      const selectionGate = new DeferredGate();
      const selectTarget = configuration.selectTarget.bind(configuration);
      vi.spyOn(configuration, "selectTarget").mockImplementation(async target => {
        await selectionGate.wait();
        return selectTarget(target);
      });
      const runtime = new WorkspaceRuntimeService(
        configuration,
        new TrackingGitClient(),
        new WorkspaceScopedMemorySnapshotStore({}),
        new FakeWatcher(),
        { autoRefresh: false }
      );
      const actionGate = new DeferredGate();
      let markReading!: () => void;
      const reading = new Promise<void>(resolve => { markReading = resolve; });
      let actionWorkspaceId: string | undefined;
      let selecting: Promise<Workspace> | undefined;
      let switching: Promise<WorkspaceRuntimeState> | undefined;

      try {
        await runtime.getState();
        await runtime.queueRepositoryOperation(
          first.selectedTarget!,
          "fetch",
          async (_path, signal) => {
            await actionGate.wait();
            markReading();
            actionWorkspaceId = readMethod === "getCurrent"
              ? (await runtime.getCurrent()).id
              : (await runtime.getState()).workspace.id;
            if (signal.aborted) {
              throw new GitError("COMMAND_CANCELLED", "自动 Fetch 已停止。");
            }
          },
          { background: true }
        );
        await actionGate.started;
        selecting = runtime.selectTarget(first.selectedTarget!);
        await selectionGate.started;
        switching = runtime.switchWorkspace(second.id);
        await new Promise(resolve => setTimeout(resolve, 0));
        actionGate.release();
        await reading;
        await new Promise(resolve => setTimeout(resolve, 0));
        selectionGate.release();

        const switched = await resolveWithin(switching, 500);
        expect(switched.workspace.id).toBe(second.id);
        expect(actionWorkspaceId).toBe(first.id);
      } finally {
        actionGate.release();
        selectionGate.release();
        await selecting?.catch(() => undefined);
        await switching?.catch(() => undefined);
        await runtime.dispose();
      }
    }
  );

  it("keeps automatic Fetch running when a foreground write prevents switching Workspace", async () => {
    const first = createWorkspace(2);
    first.id = "workspace-first";
    const second = { ...structuredClone(first), id: "workspace-second" };
    const runtime = new WorkspaceRuntimeService(
      new SwitchingConfiguration([first, second]),
      new TrackingGitClient(),
      new WorkspaceScopedMemorySnapshotStore({}),
      new FakeWatcher(),
      { autoRefresh: false }
    );
    const fetchGate = new DeferredGate();
    const writeGate = new DeferredGate();
    let fetchSignal: AbortSignal | undefined;

    try {
      await runtime.getState();
      await runtime.queueRepositoryOperation(
        first.selectedTarget!,
        "fetch",
        async (_path, signal) => {
          fetchSignal = signal;
          await fetchGate.wait();
        },
        { background: true }
      );
      await fetchGate.started;
      await runtime.queueRepositoryOperation(
        listWorkspaceTargets(first)[1]!,
        "push",
        async () => { await writeGate.wait(); }
      );
      await writeGate.started;

      await expect(runtime.switchWorkspace(second.id)).rejects.toMatchObject({
        code: "INVALID_REQUEST",
        message: "请等待当前 Workspace 操作完成后再切换。"
      });
      expect(fetchSignal?.aborted).toBe(false);
      expect((await runtime.getCurrent()).id).toBe(first.id);

      fetchGate.release();
      writeGate.release();
      await waitForState(runtime, state =>
        state.operations.every(operation => operation.state === "succeeded")
      );
      await new Promise(resolve => setTimeout(resolve, 0));
      expect((await runtime.switchWorkspace(second.id)).workspace.id).toBe(second.id);
    } finally {
      fetchGate.release();
      writeGate.release();
      await runtime.dispose();
    }
  });

  it("preserves queued Workspace switch order while automatic Fetch is stopping", async () => {
    const first = createWorkspace(1);
    first.id = "workspace-first";
    const second = { ...structuredClone(first), id: "workspace-second" };
    const runtime = new WorkspaceRuntimeService(
      new SwitchingConfiguration([first, second]),
      new TrackingGitClient(),
      new WorkspaceScopedMemorySnapshotStore({}),
      new FakeWatcher(),
      { autoRefresh: false }
    );
    let releaseFetch!: () => void;
    const fetchExit = new Promise<void>(resolve => { releaseFetch = resolve; });
    const started = new DeferredGate();

    try {
      await runtime.getState();
      await runtime.queueRepositoryOperation(
        first.selectedTarget!,
        "fetch",
        async (_path, signal) => {
          signal.addEventListener("abort", releaseFetch, { once: true });
          started.release();
          await fetchExit;
          if (signal.aborted) {
            throw new GitError("COMMAND_CANCELLED", "自动 Fetch 已停止。");
          }
        },
        { background: true }
      );
      await started.wait();
      const switching = runtime.switchWorkspace(second.id);
      const restoring = runtime.switchWorkspace(first.id);
      expect((await resolveWithin(switching, 500)).workspace.id).toBe(second.id);
      expect((await resolveWithin(restoring, 500)).workspace.id).toBe(first.id);
      expect((await runtime.getCurrent()).id).toBe(first.id);
    } finally {
      releaseFetch();
      await runtime.dispose();
    }
  });

  it("switches without waiting for superseded background status reads", async () => {
    const first = createWorkspace(5);
    first.id = "workspace_first";
    first.name = "First Workspace";
    const second = structuredClone(first);
    second.id = "workspace_second";
    second.name = "Second Workspace";
    second.path = "C:\\second";
    second.canonicalPath = "c:\\second";
    second.worktrees = second.worktrees.map(
      (worktree, index) => ({
        ...worktree,
        path: `C:\\second\\repository-${index}`,
        canonicalPath: `c:\\second\\repository-${index}`,
        head: `second-head-${index}`
      })
    );
    let releaseRead: () => void = () => undefined;
    const readBlocked = new Promise<void>((resolve) => {
      releaseRead = resolve;
    });
    const observedSignals: AbortSignal[] = [];
    const gitClient = new TrackingGitClient(
      (_callIndex, _path, options) => {
        if (options?.signal) {
          observedSignals.push(options.signal);
        }
        return readBlocked;
      }
    );
    const runtime = new WorkspaceRuntimeService(
      new SwitchingConfiguration([first, second]),
      gitClient,
      new WorkspaceScopedMemorySnapshotStore({}),
      new FakeWatcher(),
      { autoRefresh: false, concurrency: 1 }
    );

    await runtime.getState();
    await runtime.rescan();
    await waitForCondition(() => gitClient.calls.length > 0);

    let switched: WorkspaceRuntimeState;
    try {
      switched = await resolveWithin(
        runtime.switchWorkspace("workspace_second"),
        500
      );
    } finally {
      releaseRead();
    }

    expect(switched.workspace.id).toBe("workspace_second");
    expect(observedSignals.length).toBeGreaterThan(0);
    expect(
      observedSignals.every((signal) => signal.aborted)
    ).toBe(true);
    await waitForCondition(() => gitClient.active === 0);
    const settled = await runtime.getState();
    expect(settled.workspace.id).toBe("workspace_second");
    expect(settled.snapshots).toEqual([]);
    await resolveWithin(runtime.dispose(), 500);
  });

  it("returns the cached Workspace before its background topology scan completes", async () => {
    const first = createWorkspace(1);
    first.id = "workspace_first";
    const second = structuredClone(first);
    second.id = "workspace_second";
    second.name = "Second Workspace";
    const configuration =
      new BlockingRescanSwitchingConfiguration([
        first,
        second
      ]);
    const runtime = new WorkspaceRuntimeService(
      configuration,
      new TrackingGitClient(),
      new WorkspaceScopedMemorySnapshotStore({}),
      new FakeWatcher(),
      { autoRefresh: true }
    );

    try {
      const switched = await resolveWithin(
        runtime.switchWorkspace("workspace_second"),
        500
      );

      expect(switched.workspace.id).toBe("workspace_second");
      await waitForCondition(() => configuration.rescanStarted);
      expect(configuration.rescanAborted).toBe(false);
    } finally {
      await runtime.dispose();
    }
    expect(configuration.rescanAborted).toBe(true);
  });

  it("does not let an older background rescan publication roll back a newer selection", async () => {
    const workspace = createWorkspace(2);
    const configuration =
      new DeferredSummaryConfiguration(workspace);
    const runtime = new WorkspaceRuntimeService(
      configuration,
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      new FakeWatcher(),
      {
        autoRefresh: false,
        selectedTargetPollingIntervalMs: 0
      }
    );
    const target = listWorkspaceTargets(workspace)[1]!;
    let summaryGate: DeferredGate | undefined;

    try {
      await runtime.getState();
      summaryGate = configuration.deferNextSummary();
      const refresh =
        await runtime.requestWorkspaceRefresh("manual");
      await summaryGate.started;
      const selected = await resolveWithin(
        runtime.selectTarget(target),
        500
      );
      expect(selected.selectedTarget).toEqual(target);

      summaryGate.release();
      const completed = await waitForState(
        runtime,
        (state) =>
          state.operations.some(
            (operation) =>
              operation.id === refresh.operationId &&
              operation.state === "succeeded"
          )
      );
      expect(completed.workspace.selectedTarget).toEqual(target);
      expect(
        completed.workspaces.find(
          (candidate) => candidate.id === workspace.id
        )?.updatedAt
      ).toBe(completed.workspace.updatedAt);
    } finally {
      summaryGate?.release();
      await runtime.dispose();
    }
  });

  it("does not let a delayed selection publication overwrite newer rescan topology", async () => {
    const workspace = createWorkspace(2);
    const target = listWorkspaceTargets(workspace)[1]!;
    const rescanned = createWorkspace(3);
    rescanned.selectedTarget = target;
    rescanned.updatedAt = "2026-09-04T11:05:00.000Z";
    const configuration =
      new DeferredSummaryConfiguration(workspace);
    const runtime = new WorkspaceRuntimeService(
      configuration,
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      new FakeWatcher(),
      {
        autoRefresh: false,
        selectedTargetPollingIntervalMs: 0
      }
    );
    let rescanGate: DeferredGate | undefined;
    let summaryGate: DeferredGate | undefined;

    try {
      await runtime.getState();
      rescanGate = configuration.deferNextRescan();
      await runtime.requestWorkspaceRefresh("manual");
      await resolveWithin(rescanGate.started, 500);
      summaryGate = configuration.deferNextSummary();
      const selecting = runtime.selectTarget(target);
      await resolveWithin(summaryGate.started, 500);
      configuration.nextRescanWorkspace = rescanned;
      const topologyPublished = waitForEmittedState(
        runtime,
        (state) => state.workspace.worktrees.length === 3
      );
      rescanGate.release();
      await resolveWithin(
        topologyPublished,
        1_000
      );

      summaryGate.release();
      const selected = await selecting;
      expect(selected.worktrees).toHaveLength(3);
      expect(selected.selectedTarget).toEqual(target);
      const settled = await runtime.getState();
      expect(settled.workspace.worktrees).toHaveLength(3);
      expect(settled.workspace.selectedTarget).toEqual(target);
      expect(
        settled.workspaces.find(
          (candidate) => candidate.id === workspace.id
        )?.updatedAt
      ).toBe(rescanned.updatedAt);
    } finally {
      rescanGate?.release();
      summaryGate?.release();
      await runtime.dispose();
    }
  });

  it("retains document and cache cleanup warnings in the resulting runtime state", async () => {
    const workspace = createWorkspace(1);
    const configuration: WorkspaceConfigurationService =
      new FakeConfiguration(workspace);
    configuration.deleteWorkspace = async () => workspace;
    configuration.consumeCleanupWarning = () => "Workspace 配置文件未能清理。";
    const snapshotStore: RepositorySnapshotStore = new MemorySnapshotStore();
    snapshotStore.delete = async () => { throw new Error("Access denied"); };
    const runtime = new WorkspaceRuntimeService(
      configuration,
      new TrackingGitClient(),
      snapshotStore,
      new FakeWatcher(),
      { autoRefresh: false }
    );
    try {
      const state = await runtime.deleteWorkspace("deleted-workspace");
      expect(state.workspace.id).toBe(workspace.id);
      expect(state.cleanupWarning).toContain("配置文件未能清理");
      expect(state.cleanupWarning).toContain("快照或操作历史");
      expect((await runtime.getState()).cleanupWarning).toBe(state.cleanupWarning);
    } finally {
      await runtime.dispose();
    }
  });

  it("honors a queued switch back to the Workspace that is still active", async () => {
    const first = createWorkspace(1);
    first.id = "workspace-first";
    const second = { ...structuredClone(first), id: "workspace-second" };
    const runtime = new WorkspaceRuntimeService(
      new SwitchingConfiguration([first, second]),
      new TrackingGitClient(),
      new WorkspaceScopedMemorySnapshotStore({}),
      new FakeWatcher(),
      { autoRefresh: false }
    );
    try {
      await runtime.getState();
      const switched = runtime.switchWorkspace(second.id);
      const restored = runtime.switchWorkspace(first.id);
      await switched;
      expect((await restored).workspace.id).toBe(first.id);
      expect((await runtime.getCurrent()).id).toBe(first.id);
    } finally {
      await runtime.dispose();
    }
  });

  it("rejects an operation queued for another Workspace even for a shared repository", async () => {
    const workspace = createWorkspace(1);
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      new FakeWatcher(),
      { autoRefresh: false }
    );
    try {
      await expect(runtime.queueRepositoryOperation(
        workspace.selectedTarget!,
        "pull",
        async () => { throw new Error("Must not execute"); },
        { expectedWorkspaceId: "another-workspace" }
      )).rejects.toMatchObject({ code: "INVALID_REQUEST" });
      expect((await runtime.getState()).operations).toHaveLength(0);
    } finally {
      await runtime.dispose();
    }
  });

  it("does not apply a queued selection from the old Workspace to the new Workspace", async () => {
    const first = createWorkspace(2);
    first.id = "workspace-first";
    const second = { ...structuredClone(first), id: "workspace-second" };
    const runtime = new WorkspaceRuntimeService(
      new SwitchingConfiguration([first, second]),
      new TrackingGitClient(),
      new WorkspaceScopedMemorySnapshotStore({}),
      new FakeWatcher(),
      { autoRefresh: false }
    );
    try {
      await runtime.getState();
      const switching = runtime.switchWorkspace(second.id);
      const selection = runtime.selectTarget(
        listWorkspaceTargets(first)[1]!
      );
      await expect(selection).rejects.toMatchObject({
        code: "INVALID_REQUEST"
      });
      await switching;
      const state = await runtime.getState();
      expect(state.workspace.id).toBe(second.id);
      expect(state.workspace.selectedTarget).toEqual(second.selectedTarget);
    } finally {
      await runtime.dispose();
    }
  });

  it("cancels the startup topology scan before switching Workspace", async () => {
    const first = createWorkspace(1);
    first.id = "workspace_first";
    const second = structuredClone(first);
    second.id = "workspace_second";
    second.name = "Second Workspace";
    const configuration =
      new BlockingRescanSwitchingConfiguration([
        first,
        second
      ]);
    const runtime = new WorkspaceRuntimeService(
      configuration,
      new TrackingGitClient(),
      new WorkspaceScopedMemorySnapshotStore({}),
      new FakeWatcher(),
      { autoRefresh: true }
    );

    await runtime.getState();
    await waitForCondition(
      () => configuration.rescanStarted
    );
    const switched = await resolveWithin(
      runtime.switchWorkspace("workspace_second"),
      500
    );

    expect(configuration.rescanAborted).toBe(true);
    expect(switched.workspace.id).toBe("workspace_second");
    await runtime.dispose();
  });

  it.each(["focus", "heartbeat", "workspace-change"] as const)(
    "recovers missed content events on %s while preserving unchanged cached versions",
    async (reason) => {
      const workspace = createWorkspace(1);
      const target = workspace.selectedTarget as RepositoryTarget;
      const gitClient = new TrackingGitClient(undefined, [{
        path: "src/app.ts",
        indexStatus: ".",
        worktreeStatus: "M",
        kind: "ordinary"
      }]);
      let now = "2026-10-20T00:00:00.000Z";
      let contentFingerprint = "original";
      const read = gitClient.readRepositorySnapshot.bind(gitClient);
      const reads = vi.spyOn(gitClient, "readRepositorySnapshot")
        .mockImplementation(async (path, options) => ({
          ...await read(path, options),
          contentFingerprint,
          refreshedAt: now
        }));
      const runtime = new WorkspaceRuntimeService(
        new FakeConfiguration(workspace),
        gitClient,
        new MemorySnapshotStore(),
        new FakeWatcher(),
        {
          autoRefresh: false,
          selectedTargetHeartbeatIntervalMs: reason === "heartbeat" ? 40 : 0,
          staleAfterMs: 1,
          clock: () => now
        }
      );
      const refresh = async () => {
        const previousCalls = gitClient.calls.length;
        now = new Date(Date.parse(now) + 60_000).toISOString();
        if (reason === "focus") await runtime.refreshStaleOnFocus();
        if (reason === "workspace-change") await runtime.selectTarget(target);
        return waitForState(runtime, (state) =>
          gitClient.calls.length > previousCalls &&
          !state.snapshots[0]?.refreshPending
        );
      };
      try {
        await runtime.requestWorkspaceRefresh("manual");
        const initial = await waitForState(runtime, (state) =>
          state.monitor.mode === "watching" &&
          state.snapshots[0]?.contentVersion === 1 &&
          state.operations.some((operation) => operation.state === "succeeded")
        );
        expect((await refresh()).snapshots[0]?.contentVersion).toBe(1);

        contentFingerprint = "edited-with-the-same-path-and-status";
        expect((await refresh()).snapshots[0]?.contentVersion).toBe(2);
        expect((await refresh()).snapshots[0]?.contentVersion).toBe(2);
        expect(reads.mock.calls.every(([, options]) => !options?.includeChangeStats)).toBe(true);
        expect(reads.mock.calls.every(([, options]) => options?.includeContentFingerprint)).toBe(true);
        expect((await runtime.getState()).operations.map((operation) => operation.id))
          .toEqual(initial.operations.map((operation) => operation.id));
      } finally {
        await runtime.dispose();
      }
    }
  );

  it("keeps the changes revision stable for remote-only updates while detecting local content edits", async () => {
    const workspace = createWorkspace(1);
    const gitClient = new TrackingGitClient(undefined, [{
      path: "src/app.ts", indexStatus: ".", worktreeStatus: "M", kind: "ordinary"
    }]);
    let now = "2026-11-05T00:00:00.000Z";
    let behind = 0;
    let contentFingerprint = "original";
    const read = gitClient.readRepositorySnapshot.bind(gitClient);
    const reads = vi.spyOn(gitClient, "readRepositorySnapshot")
      .mockImplementation(async (path, options) => ({
        ...await read(path, options),
        upstream: "origin/main", behind, contentFingerprint, refreshedAt: now
      }));
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace), gitClient,
      new MemorySnapshotStore(), new FakeWatcher(),
      { autoRefresh: false, selectedTargetHeartbeatIntervalMs: 0, staleAfterMs: 1, clock: () => now }
    );
    const refresh = async () => {
      const previousReads = reads.mock.calls.length;
      now = new Date(Date.parse(now) + 60_000).toISOString();
      await runtime.refreshStaleOnFocus();
      return waitForState(runtime, state =>
        reads.mock.calls.length > previousReads && !state.snapshots[0]?.refreshPending
      );
    };
    try {
      await runtime.requestWorkspaceRefresh("manual");
      const initial = await waitForState(runtime, state =>
        state.snapshots[0]?.contentVersion === 1 &&
        state.operations.some(operation => operation.state === "succeeded")
      );
      expect(initial.snapshots[0]?.changesRevision).toBeTruthy();
      behind = 3;
      const fetched = await refresh();
      expect(fetched.snapshots[0]?.behind).toBe(3);
      expect(fetched.snapshots[0]?.contentVersion).toBe(2);
      expect(fetched.snapshots[0]?.changesRevision).toBe(initial.snapshots[0]?.changesRevision);
      contentFingerprint = "edited-with-the-same-path-and-status";
      const edited = await refresh();
      expect(edited.snapshots[0]?.changesRevision).not.toBe(fetched.snapshots[0]?.changesRevision);
    } finally {
      await runtime.dispose();
    }
  });

  it("keeps no-op refreshes stable and advances content versions only for relevant watcher changes", async () => {
    const workspace = createWorkspace(1);
    const target =
      workspace.selectedTarget as RepositoryTarget;
    const gitClient = new TrackingGitClient(undefined, [
      {
        path: "src/app.ts",
        indexStatus: ".",
        worktreeStatus: "M",
        kind: "ordinary"
      }
    ]);
    const watcher = new FakeWatcher();
    let now = "2026-09-17T12:00:00.000Z";
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      gitClient,
      new MemorySnapshotStore(),
      watcher,
      {
        autoRefresh: false,
        currentTargetDebounceMs: 1,
        currentTargetMinIntervalMs: 0,
        selectedTargetHeartbeatIntervalMs: 40,
        staleAfterMs: 1,
        clock: () => now
      }
    );

    await runtime.requestWorkspaceRefresh("manual");
    const initial = await waitForState(
      runtime,
      (state) =>
        state.monitor.mode === "watching" &&
        state.snapshots[0]?.contentVersion === 1 &&
        state.operations.some(
          (operation) =>
            operation.kind === "scan" &&
            operation.state === "succeeded"
        )
    );
    const initialOperationIds = initial.operations.map(
      (operation) => operation.id
    );

    now = "2026-09-17T12:01:00.000Z";
    const heartbeat = await waitForState(
      runtime,
      (state) =>
        gitClient.calls.length >= 2 &&
        !state.snapshots[0]?.refreshPending
    );

    expect(heartbeat.snapshots[0]?.contentVersion).toBe(1);
    expect(
      heartbeat.operations.map((operation) => operation.id)
    ).toEqual(initialOperationIds);

    const callsBeforeIgnoredEvent = gitClient.calls.length;
    watcher.emitPath(
      "C:\\root\\repository-0\\build\\generated.js",
      target
    );
    const ignored = await waitForState(
      runtime,
      (state) =>
        gitClient.calls.length > callsBeforeIgnoredEvent &&
        !state.snapshots[0]?.refreshPending
    );
    expect(ignored.snapshots[0]?.contentVersion).toBe(1);

    watcher.emitPath("C:\\root\\repository-0\\src\\app.ts", target);
    const watched = await waitForState(
      runtime,
      (state) =>
        state.snapshots[0]?.contentVersion === 2
    );

    expect(watched.snapshots[0]?.contentVersion).toBe(2);
    expect(
      watched.operations.map((operation) => operation.id)
    ).toEqual(initialOperationIds);

    watcher.emitPath(
      "C:\\root\\repository-0\\.git\\index",
      target
    );
    const metadataChanged = await waitForState(
      runtime,
      (state) =>
        state.snapshots[0]?.contentVersion === 3
    );
    expect(
      metadataChanged.snapshots[0]?.contentVersion
    ).toBe(3);
    await runtime.dispose();
  });

  it("deduplicates nested repository watches and routes events to the deepest worktree", async () => {
    const workspace = createNestedRepositoriesWorkspace();
    const gitClient = new TrackingGitClient();
    const watcher = new FakeWatcher();
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      gitClient,
      new MemorySnapshotStore(),
      watcher,
      {
        autoRefresh: false,
        currentTargetDebounceMs: 1,
        backgroundTargetDebounceMs: 1,
        currentTargetMinIntervalMs: 0,
        backgroundTargetMinIntervalMs: 0,
        selectedTargetPollingIntervalMs: 0
      }
    );

    await runtime.requestWorkspaceRefresh("manual");
    await waitForState(
      runtime,
      (state) =>
        state.monitor.mode === "watching" &&
        state.operations.some(
          (operation) =>
            operation.kind === "scan" &&
            operation.state === "succeeded"
        )
    );

    expect(
      watcher.registrations.map(({ path }) => path)
    ).toEqual(["C:\\root"]);

    gitClient.calls.length = 0;
    const rootTarget =
      workspace.selectedTarget as RepositoryTarget;
    watcher.emitPath(
      "C:\\root\\child\\src\\app.ts",
      rootTarget
    );

    await waitForCondition(() => gitClient.calls.length === 1);
    expect(gitClient.calls).toEqual(["C:\\root\\child"]);
    await runtime.dispose();
  });

  it.each([
    ["C:\\Repo", "c:/repo/child", ["C:\\Repo"]],
    ["C:\\repo", "C:\\repository", ["C:\\repo", "C:\\repository"]],
    ["\\\\server\\share\\repo", "//SERVER/share/repo/child", ["\\\\server\\share\\repo"]],
    ["C:\\", "C:\\repo", ["C:\\"]]
  ] as const)("keeps watcher path containment for %s and %s", async (parent, child, expected) => {
    const workspace = createWorkspace(2);
    [parent, child].forEach((path, index) => {
      workspace.worktrees[index]!.path = path;
      workspace.worktrees[index]!.gitDir = `${path}\\.git`;
      workspace.repositories[index]!.commonDir = `${path}\\.git`;
    });
    const watcher = new FakeWatcher();
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      watcher,
      { autoRefresh: false, selectedTargetPollingIntervalMs: 0 }
    );
    try {
      await runtime.rescan();
      await waitForState(runtime, (state) => state.monitor.mode === "watching");
      expect(watcher.registrations.map(({ path }) => path)).toEqual(expected);
    } finally {
      await runtime.dispose();
    }
  });

  it("builds watcher registrations without repeatedly scanning workspace records", async () => {
    const workspace = createWorkspace(96);
    const firstRepository = workspace.repositories[0];
    const firstWorktree = workspace.worktrees[0];
    if (!firstRepository || !firstWorktree) {
      throw new Error("Workspace fixture is incomplete.");
    }

    firstRepository.commonDir = "C:\\metadata\\repository-first";
    firstWorktree.path = "C:\\worktrees\\repository-first";
    firstWorktree.gitDir = "C:\\metadata\\worktree-first";
    workspace.repositories.unshift({
      ...firstRepository,
      id: firstRepository.id.toLocaleUpperCase("en-US"),
      commonDir: "C:\\metadata\\repository-case-mismatch"
    });
    workspace.repositories.push({
      ...firstRepository,
      commonDir: "C:\\metadata\\repository-duplicate"
    });
    workspace.worktrees.unshift({
      ...firstWorktree,
      id: firstWorktree.id.toLocaleUpperCase("en-US"),
      path: "C:\\worktrees\\worktree-case-mismatch"
    });
    workspace.worktrees.push({
      ...firstWorktree,
      path: "C:\\worktrees\\worktree-duplicate",
      gitDir: "C:\\metadata\\worktree-duplicate"
    });

    const repositoryFind = vi.spyOn(
      workspace.repositories,
      "find"
    );
    const worktreeFind = vi.spyOn(workspace.worktrees, "find");
    const normalizedPaths = vi.spyOn(String.prototype, "toLocaleLowerCase");
    const configuration: WorkspaceConfigurationService = {
      getCurrent: async () => workspace,
      rescan: async () => workspace,
      excludeRepository: async () => workspace,
      setGroupCollapsed: async () => workspace,
      selectTarget: async () => workspace
    };
    let observeRegistrations:
      | ((observation: {
          repositoryFindCalls: number;
          worktreeFindCalls: number;
          normalizedPaths: number;
          paths: string[];
        }) => void)
      | undefined;
    const registrationsObserved = new Promise<{
      repositoryFindCalls: number;
      worktreeFindCalls: number;
      normalizedPaths: number;
      paths: string[];
    }>((resolve) => {
      observeRegistrations = resolve;
    });
    const watcher: WorkspaceWatcher = {
      watch: async (registrations) => {
        observeRegistrations?.({
          repositoryFindCalls: repositoryFind.mock.calls.length,
          worktreeFindCalls: worktreeFind.mock.calls.length,
          normalizedPaths: normalizedPaths.mock.calls.length,
          paths: registrations.map(({ path }) => path)
        });
        return { close: () => undefined };
      }
    };
    const runtime = new WorkspaceRuntimeService(
      configuration,
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      watcher,
      {
        autoRefresh: false,
        watcherRegistrationLimit: 200,
        selectedTargetPollingIntervalMs: 0
      }
    );

    try {
      await runtime.getState();
      repositoryFind.mockClear();
      worktreeFind.mockClear();
      normalizedPaths.mockClear();
      await runtime.rescan();
      const observation = await registrationsObserved;

      expect(observation.repositoryFindCalls).toBe(0);
      expect(observation.worktreeFindCalls).toBe(0);
      expect(observation.normalizedPaths).toBeLessThan(96 * 20);
      expect(observation.paths).toEqual(
        expect.arrayContaining([
          "C:\\metadata\\repository-first",
          "C:\\metadata\\worktree-first",
          "C:\\worktrees\\repository-first"
        ])
      );
      expect(observation.paths).not.toEqual(
        expect.arrayContaining([
          "C:\\metadata\\repository-case-mismatch",
          "C:\\metadata\\repository-duplicate",
          "C:\\metadata\\worktree-duplicate",
          "C:\\worktrees\\worktree-case-mismatch",
          "C:\\worktrees\\worktree-duplicate"
        ])
      );
    } finally {
      normalizedPaths.mockRestore();
      await runtime.dispose();
    }
  });

  it("preserves watcher route precedence, Windows paths, and target fallback", async () => {
    const workspace = addLinkedWorktree(createNestedRepositoriesWorkspace());
    const primary = workspace.selectedTarget as RepositoryTarget;
    const child = { repositoryId: "repository-1", worktreeId: "worktree-1" };
    const linked = { repositoryId: "repository-0", worktreeId: "worktree-linked" };
    const unknown = { repositoryId: "unknown", worktreeId: "unknown" };
    const childRepository = workspace.repositories[1]!;
    const childWorktree = workspace.worktrees[1]!;
    const linkedWorktree = workspace.worktrees[2]!;
    childRepository.commonDir = "C:\\root\\.git\\modules\\child";
    childWorktree.gitDir = childRepository.commonDir;
    childWorktree.path = "C:\\root\\..project";
    linkedWorktree.gitDir = `${childRepository.commonDir}\\worktrees\\linked`;
    const watcher = new FakeWatcher();
    const request = vi
      .spyOn(WorkspaceRefreshScheduler.prototype, "request")
      .mockImplementation(() => undefined);
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      watcher,
      { autoRefresh: false, selectedTargetPollingIntervalMs: 0 }
    );

    try {
      await runtime.rescan();
      await waitForState(runtime, (state) => state.monitor.mode === "watching");
      const cases: Array<{
        path: string;
        target: RepositoryTarget;
        expected: RepositoryTarget[];
        force?: boolean;
      }> = [
        // Linked metadata wins even inside another repository's commonDir.
        { path: `${linkedWorktree.gitDir}\\index`, target: primary, expected: [linked], force: true },
        { path: `${linkedWorktree.gitDir}\\index.lock`, target: primary, expected: [] },
        // The deepest commonDir wins over the root repository's commonDir.
        { path: `${childRepository.commonDir}\\HEAD`, target: primary, expected: [child], force: true },
        { path: "c:/ROOT/.GIT/refs/heads/main", target: child, expected: [primary, linked], force: true },
        { path: "C:\\root\\.git\\packed-refs.lock", target: primary, expected: [] },
        // A legal directory name starting with ".." is still a nested Worktree.
        { path: "c:/ROOT/..PROJECT/src/app.ts", target: primary, expected: [child] },
        { path: "C:\\root\\..project\\dependency.lock", target: primary, expected: [child] },
        { path: "C:\\root\\..project-sibling\\app.ts", target: child, expected: [primary] },
        { path: "C:\\root\\repository-0-linked\\src\\app.ts", target: primary, expected: [linked] },
        { path: "D:\\outside\\app.ts", target: child, expected: [child] },
        { path: "D:\\outside\\app.ts", target: unknown, expected: [] },
        { path: "D:\\outside\\app.ts", target: { ...child, repositoryId: "REPOSITORY-1" }, expected: [] }
      ];
      for (const scenario of cases) {
        request.mockClear();
        watcher.emitPath(scenario.path, scenario.target);
        if (scenario.expected.length === 0) {
          expect(request, scenario.path).not.toHaveBeenCalled();
        } else {
          expect(request, scenario.path).toHaveBeenCalledExactlyOnceWith(
            scenario.expected,
            "watcher",
            scenario.force ?? false
          );
        }
      }
    } finally {
      await runtime.dispose();
      request.mockRestore();
    }
  });

  it("rebuilds watcher routing when topology changes and ignores older generation callbacks", async () => {
    const workspace = createWorkspace(1);
    const expanded = addLinkedWorktree(workspace);
    expanded.worktrees[1]!.path = "D:\\linked-worktree";
    const primary = workspace.selectedTarget as RepositoryTarget;
    const linked = { repositoryId: "repository-0", worktreeId: "worktree-linked" };
    const configuration = new FakeConfiguration(workspace);
    const callbacks: Array<(event: WorkspaceWatchEvent) => void> = [];
    const watcher: WorkspaceWatcher = {
      watch: async (_registrations, onChange) => {
        callbacks.push(onChange);
        return { close: () => undefined };
      }
    };
    const request = vi
      .spyOn(WorkspaceRefreshScheduler.prototype, "request")
      .mockImplementation(() => undefined);
    const runtime = new WorkspaceRuntimeService(
      configuration,
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      watcher,
      { autoRefresh: false, selectedTargetPollingIntervalMs: 0 }
    );
    try {
      await runtime.rescan();
      await waitForCondition(() => callbacks.length === 1);
      configuration.nextRescanWorkspace = expanded;
      await runtime.rescan();
      await waitForCondition(() => callbacks.length === 2);
      request.mockClear();

      const metadataEvent = { path: "C:\\root\\repository-0\\.git\\HEAD", target: primary };
      callbacks[0]?.(metadataEvent);
      expect(request).not.toHaveBeenCalled();
      callbacks[1]?.(metadataEvent);
      expect(request).toHaveBeenLastCalledWith([primary, linked], "watcher", true);
      callbacks[1]?.({ path: "D:\\linked-worktree\\src\\app.ts", target: primary });
      expect(request).toHaveBeenLastCalledWith([linked], "watcher", false);

      configuration.nextRescanWorkspace = workspace;
      await runtime.rescan();
      await waitForCondition(() => callbacks.length === 3);
      request.mockClear();
      callbacks[1]?.(metadataEvent);
      callbacks[2]?.({ path: "D:\\linked-worktree\\src\\app.ts", target: linked });
      expect(request).not.toHaveBeenCalled();
      callbacks[2]?.(metadataEvent);
      expect(request).toHaveBeenCalledExactlyOnceWith([primary], "watcher", true);
    } finally {
      await runtime.dispose();
      request.mockRestore();
    }
  });

  it("deduplicates nested Git watches, routes linked metadata, and ignores transient Git locks", async () => {
    const workspace = addLinkedWorktree(createWorkspace(1));
    const gitClient = new TrackingGitClient();
    const watcher = new FakeWatcher();
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      gitClient,
      new MemorySnapshotStore(),
      watcher,
      {
        autoRefresh: false,
        currentTargetDebounceMs: 1,
        backgroundTargetDebounceMs: 1,
        selectedTargetPollingIntervalMs: 0
      }
    );

    await runtime.requestWorkspaceRefresh("manual");
    await waitForState(
      runtime,
      (state) =>
        state.monitor.mode === "watching" &&
        state.operations.some(
          (operation) =>
            operation.kind === "scan" &&
            operation.state === "succeeded"
        )
    );

    expect(
      watcher.registrations.map(({ path }) => path).sort()
    ).toEqual(
      [
        "C:\\root\\repository-0",
        "C:\\root\\repository-0-linked"
      ].sort()
    );

    gitClient.calls.length = 0;
    const primary = workspace.selectedTarget as RepositoryTarget;
    const linkedGitDir =
      "C:\\root\\repository-0\\.git\\worktrees\\repository-0-linked";

    watcher.emitPath(`${linkedGitDir}\\index.lock`, primary);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(gitClient.calls).toHaveLength(0);

    watcher.emitPath(`${linkedGitDir}\\index`, primary);
    await waitForCondition(() => gitClient.calls.length === 1);
    expect(gitClient.calls[0]).toBe(
      "C:\\root\\repository-0-linked"
    );

    await runtime.dispose();
  });

  it("coalesces watcher events that arrive during an in-flight refresh into one trailing refresh", async () => {
    const workspace = createWorkspace(1);
    const gitClient = new TrackingGitClient();
    const watcher = new FakeWatcher();
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      gitClient,
      new MemorySnapshotStore(),
      watcher,
      {
        autoRefresh: false,
        currentTargetDebounceMs: 1,
        selectedTargetPollingIntervalMs: 0
      }
    );
    const target = workspace.selectedTarget as RepositoryTarget;

    await runtime.requestWorkspaceRefresh("manual");
    const initial = await waitForState(
      runtime,
      (state) =>
        state.monitor.mode === "watching" &&
        state.operations.some(
          (operation) =>
            operation.kind === "scan" &&
            operation.state === "succeeded"
        )
    );
    const initialOperationIds = initial.operations.map(
      (operation) => operation.id
    );
    gitClient.calls.length = 0;

    watcher.emit(target);
    await waitForCondition(() => gitClient.calls.length === 1);
    for (let index = 0; index < 6; index += 1) {
      watcher.emit(target);
    }

    await waitForCondition(() => gitClient.calls.length === 2);
    await new Promise((resolve) => setTimeout(resolve, 60));
    const completed = await runtime.getState();

    expect(gitClient.calls).toHaveLength(2);
    expect(
      completed.operations.map((operation) => operation.id)
    ).toEqual(initialOperationIds);
    await runtime.dispose();
  });

  it("serializes whole-snapshot persistence so an older save cannot overwrite a newer state", async () => {
    const workspace = createWorkspace(2);
    const snapshotStore = new TrackingSnapshotStore();
    const watcher = new FakeWatcher();
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      snapshotStore,
      watcher,
      {
        autoRefresh: false,
        currentTargetDebounceMs: 1,
        backgroundTargetDebounceMs: 1,
        selectedTargetPollingIntervalMs: 0
      }
    );

    await runtime.requestWorkspaceRefresh("manual");
    await waitForState(
      runtime,
      (state) =>
        state.monitor.mode === "watching" &&
        state.operations.some(
          (operation) =>
            operation.kind === "scan" &&
            operation.state === "succeeded"
        )
    );
    snapshotStore.reset();

    const targets = listWorkspaceTargets(workspace);
    watcher.emit(targets[0] as RepositoryTarget);
    await waitForCondition(() => snapshotStore.saveCalls >= 1);
    watcher.emit(targets[1] as RepositoryTarget);
    await waitForCondition(() => snapshotStore.saveCalls >= 2);
    await runtime.dispose();

    expect(snapshotStore.maxActive).toBe(1);
  });

  it("retries the final snapshot save during disposal after a transient persistence failure", async () => {
    const workspace = createWorkspace(1);
    const snapshotStore = new FailingOnceSnapshotStore();
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      snapshotStore,
      new FakeWatcher(),
      {
        autoRefresh: false,
        selectedTargetPollingIntervalMs: 0
      }
    );

    await runtime.requestWorkspaceRefresh("manual");
    await waitForState(
      runtime,
      (state) =>
        state.snapshots[0]?.refreshPending === false &&
        state.operations.some(
          (operation) =>
            operation.kind === "scan" &&
            operation.state === "failed"
        )
    );
    await runtime.dispose();

    expect(snapshotStore.saveCalls).toBe(2);
    expect(snapshotStore.saved).toEqual([
      expect.objectContaining({
        repositoryId: "repository-0",
        worktreeId: "worktree-0",
        stale: false,
        refreshPending: false
      })
    ]);
  });

  it("does not overwrite persisted snapshots when cache loading fails before disposal", async () => {
    const workspace = createWorkspace(1);
    const snapshotStore = new FailingLoadSnapshotStore();
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      snapshotStore,
      new FakeWatcher(),
      {
        autoRefresh: false
      }
    );

    await expect(runtime.getState()).resolves.toMatchObject({
      snapshots: []
    });
    await runtime.dispose();

    expect(snapshotStore.saveCalls).toBe(0);
  });

  it("waits for an in-flight status read before starting a mutation on the same Worktree", async () => {
    const workspace = createWorkspace(1);
    let releaseFirstRead: (() => void) | undefined;
    const firstRead = new Promise<void>((resolve) => {
      releaseFirstRead = resolve;
    });
    const gitClient = new TrackingGitClient(
      async (callIndex) => {
        if (callIndex === 0) {
          await firstRead;
        }
      }
    );
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      gitClient,
      new MemorySnapshotStore(),
      new FakeWatcher(),
      {
        autoRefresh: false,
        selectedTargetPollingIntervalMs: 0
      }
    );
    const target = workspace.selectedTarget as RepositoryTarget;

    await runtime.requestWorkspaceRefresh("manual");
    await waitForCondition(() => gitClient.calls.length === 1);
    let mutationStarted = false;
    const mutation = runtime.runWorktreeMutation(
      target,
      "stage",
      async () => {
        mutationStarted = true;
      }
    );

    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(mutationStarted).toBe(false);
    releaseFirstRead?.();
    await mutation;
    expect(mutationStarted).toBe(true);
    await runtime.dispose();
  });

  it("closes a stale watcher when a newer monitoring restart wins the race", async () => {
    const workspace = createWorkspace(1);
    const watcher = new RacingWatcher();
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      watcher,
      {
        autoRefresh: false,
        selectedTargetPollingIntervalMs: 0
      }
    );

    await runtime.rescan();
    await waitForCondition(() => watcher.watchCalls === 1);
    await runtime.rescan();
    await waitForCondition(
      () => watcher.watchCalls === 2 && watcher.activeHandles === 1
    );
    await new Promise((resolve) => setTimeout(resolve, 60));

    expect(watcher.activeHandles).toBe(1);
    expect(watcher.closedHandles).toBe(1);
    await runtime.dispose();
    expect(watcher.activeHandles).toBe(0);
  });

  it("recovers active persisted operations as interrupted without inventing a Git result", async () => {
    const workspace = createWorkspace(1);
    const operationStore = new MemoryOperationStore([
      {
        id: "operation_7_20260904110000000",
        kind: "worktree-move",
        scope: "repository",
        targetIds: [
          "repository-0:worktree-0"
        ],
        state: "running",
        progress: 0.5,
        succeeded: 0,
        failed: 0,
        message: "Moving Worktree.",
        startedAt: "2026-09-04T11:00:00.000Z"
      },
      {
        id: "operation_6_20260904100000000",
        kind: "fetch",
        scope: "repository",
        targetIds: [
          "repository-0:worktree-0"
        ],
        state: "succeeded",
        progress: 1,
        succeeded: 1,
        failed: 0,
        message: "Fetch completed.",
        finishedAt: "2026-09-04T10:00:00.000Z"
      },
      {
        id: "operation_5_20260904095900000",
        kind: "status",
        scope: "workspace",
        targetIds: ["repository-0:worktree-0"],
        state: "succeeded",
        progress: 1,
        succeeded: 1,
        failed: 0,
        message: "Legacy automatic refresh.",
        finishedAt: "2026-09-04T09:59:00.000Z"
      },
      {
        id: "operation_4_20260904095800000",
        kind: "status",
        scope: "workspace",
        targetIds: ["repository-0:worktree-0"],
        state: "running",
        progress: 0.5,
        succeeded: 0,
        failed: 0,
        message: "Legacy running refresh.",
        startedAt: "2026-09-04T09:58:00.000Z"
      },
      {
        id: "operation_3_20260904095700000",
        kind: "status",
        scope: "workspace",
        targetIds: ["repository-0:worktree-0"],
        state: "failed",
        progress: 1,
        succeeded: 0,
        failed: 1,
        message: "Legacy refresh failure.",
        finishedAt: "2026-09-04T09:57:00.000Z"
      }
    ]);
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      new FakeWatcher(),
      {
        autoRefresh: false,
        operationStore,
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );

    const state = await runtime.getState();
    expect(state.operations[0]).toMatchObject({
      id: "operation_7_20260904110000000",
      state: "interrupted",
      progress: 1,
      succeeded: 0,
      failed: 0,
      finishedAt: "2026-09-04T12:00:00.000Z",
      message: expect.stringContaining(
        "未假定操作成功、失败或已回滚"
      )
    });
    expect(state.operations[1]).toMatchObject({
      state: "succeeded",
      message: "Fetch completed."
    });
    expect(state.operations[2]).toMatchObject({
      kind: "status",
      state: "failed",
      message: "Legacy refresh failure."
    });
    expect(state.operations).toHaveLength(3);

    await runtime.dispose();
    expect(operationStore.saved).toHaveLength(3);
    expect(operationStore.saved[0]).toMatchObject({
      state: "interrupted"
    });
    expect(
      operationStore.saved.some(
        (operation) =>
          operation.kind === "status" &&
          operation.state === "succeeded"
      )
    ).toBe(false);
  });

  it("persists terminal operation transitions for the next launch", async () => {
    const workspace = createWorkspace(1);
    const target =
      workspace.selectedTarget as RepositoryTarget;
    const operationStore = new MemoryOperationStore();
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      new FakeWatcher(),
      {
        autoRefresh: false,
        operationStore,
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );

    const accepted = await runtime.queueRepositoryOperation(
      target,
      "fetch",
      async () => undefined
    );
    await waitForState(
      runtime,
      (state) =>
        state.operations.some(
          (operation) =>
            operation.id === accepted.operationId &&
            operation.state === "succeeded"
        )
    );
    await runtime.dispose();

    expect(
      operationStore.saved.find(
        (operation) =>
          operation.id === accepted.operationId
      )
    ).toMatchObject({
      state: "succeeded",
      progress: 1,
      succeeded: 1
    });
  });

  it("falls back to polling when file watching cannot start", async () => {
    const workspace = createWorkspace(1);
    const diagnostics: WorkspaceRefreshDiagnostic[] = [];
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      new FailingWatcher(),
      {
        autoRefresh: false,
        pollingIntervalMs: 60_000,
        onDiagnostic: (diagnostic) => {
          diagnostics.push(diagnostic);
        },
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );

    await runtime.requestWorkspaceRefresh("manual");
    const state = await waitForState(
      runtime,
      (candidate) => candidate.monitor.mode === "polling"
    );

    expect(state.monitor.message).toContain("已降级为低频轮询");
    expect(diagnostics).toContainEqual(
      expect.objectContaining({
        name: "workspace.monitor-fallback",
        level: "warning",
        context: expect.objectContaining({
          monitorMode: "polling",
          activeTargetCount: 1
        })
      })
    );
    expect(JSON.stringify(diagnostics)).not.toContain(
      "repository-0"
    );
    await runtime.dispose();
  });

  it("bounds watcher debounce during continuous writes without bypassing minimum refresh intervals", async () => {
    vi.useFakeTimers();
    const workspace = createWorkspace(2);
    const targets = listWorkspaceTargets(workspace);
    const startedAt = Date.now();
    const calls: Array<{ at: number; worktreeId: string; forceContentVersion: boolean }> = [];
    const scheduler = new WorkspaceRefreshScheduler({
      selectedDebounceMs: 40,
      backgroundDebounceMs: 200,
      selectedMinIntervalMs: 100,
      backgroundMinIntervalMs: 500,
      heartbeatIntervalMs: 0,
      selectedPollingIntervalMs: 0,
      backgroundPollingIntervalMs: 0,
      clock: () => "2026-10-05T12:00:00.000Z",
      isStale: () => false,
      execute: async (requests) => {
        calls.push(...requests.map((request) => ({
          at: Date.now() - startedAt,
          worktreeId: request.target.worktreeId,
          forceContentVersion: request.forceContentVersion
        })));
        return {
          requested: requests.length,
          succeeded: requests.length,
          failed: 0,
          changed: requests.length,
          failures: []
        };
      }
    });
    scheduler.updateWorkspace(workspace);
    scheduler.activateWatching();
    try {
      scheduler.request(targets, "watcher", true);
      for (let elapsed = 10; elapsed <= 600; elapsed += 10) {
        await vi.advanceTimersByTimeAsync(10);
        scheduler.request(targets, "watcher", true);
      }
      const selectedCalls = calls.filter((call) => call.worktreeId === targets[0]?.worktreeId);
      const backgroundCalls = calls.filter((call) => call.worktreeId === targets[1]?.worktreeId);
      expect(selectedCalls.map((call) => call.at)).toEqual([100, 200, 300, 400, 500, 600]);
      expect(backgroundCalls.map((call) => call.at)).toEqual([500]);
      expect(calls.every((call) => call.forceContentVersion)).toBe(true);

      await vi.advanceTimersByTimeAsync(400);
      expect(calls.filter((call) => call.worktreeId === targets[0]?.worktreeId).at(-1)?.at).toBe(700);
      expect(calls.filter((call) => call.worktreeId === targets[1]?.worktreeId).at(-1)?.at).toBe(1000);
    } finally {
      scheduler.dispose();
      vi.useRealTimers();
    }
  });

  it("polls selected and background targets on separate distributed schedules", async () => {
    vi.useFakeTimers();
    const workspace = createWorkspace(3);
    const selected =
      workspace.selectedTarget as RepositoryTarget;
    const firstBackgroundTarget =
      workspace.groups[0]?.targets[1] as RepositoryTarget;
    const secondBackgroundTarget =
      workspace.groups[0]?.targets[2] as RepositoryTarget;
    const startedAt = Date.now();
    const calls: Array<{
      at: number;
      target: RepositoryTarget;
    }> = [];
    const scheduler = new WorkspaceRefreshScheduler({
      selectedDebounceMs: 1,
      backgroundDebounceMs: 1,
      selectedMinIntervalMs: 1,
      backgroundMinIntervalMs: 1,
      heartbeatIntervalMs: 0,
      selectedPollingIntervalMs: 30,
      backgroundPollingIntervalMs: 70,
      clock: () => "2026-09-20T12:00:00.000Z",
      isStale: () => true,
      execute: async (requests) => {
        for (const request of requests) {
          calls.push({
            at: Date.now() - startedAt,
            target: request.target
          });
        }
        return {
          requested: requests.length,
          succeeded: requests.length,
          failed: 0,
          changed: 0,
          failures: []
        };
      }
    });

    scheduler.updateWorkspace(workspace);
    scheduler.activatePolling();
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(calls[0]?.target).toEqual(selected);
      expect(calls).toHaveLength(1);

      await vi.advanceTimersByTimeAsync(35);
      const firstBackgroundCall = calls.find((call) =>
        repositoryTargetsMatch(
          call.target,
          firstBackgroundTarget
        )
      );
      expect(firstBackgroundCall?.at).toBe(35);

      await vi.advanceTimersByTimeAsync(35);
      const secondBackgroundCall = calls.find((call) =>
        repositoryTargetsMatch(
          call.target,
          secondBackgroundTarget
        )
      );
      expect(secondBackgroundCall?.at).toBe(70);
      expect(secondBackgroundCall?.at).toBeGreaterThan(
        firstBackgroundCall?.at ?? 0
      );
    } finally {
      scheduler.dispose();
      vi.useRealTimers();
    }
  });

  it("pauses watcher heartbeat in the background and checks the selected target on return", async () => {
    vi.useFakeTimers();
    const workspace = createWorkspace(1);
    const reasons: string[] = [];
    const scheduler = new WorkspaceRefreshScheduler({
      selectedDebounceMs: 1,
      backgroundDebounceMs: 1,
      selectedMinIntervalMs: 1,
      backgroundMinIntervalMs: 1,
      heartbeatIntervalMs: 20,
      selectedPollingIntervalMs: 30,
      backgroundPollingIntervalMs: 140,
      clock: () => "2026-09-20T12:00:00.000Z",
      isStale: () => true,
      execute: async (requests) => {
        reasons.push(...requests.map((request) => request.reason));
        return {
          requested: requests.length,
          succeeded: requests.length,
          failed: 0,
          changed: 0,
          failures: []
        };
      }
    });

    scheduler.updateWorkspace(workspace);
    scheduler.activateWatching();
    try {
      scheduler.setForeground(false);
      await vi.advanceTimersByTimeAsync(60);
      expect(reasons).toHaveLength(0);

      scheduler.setForeground(true);
      scheduler.requestSelectedIfStale("focus");
      await vi.advanceTimersByTimeAsync(0);
      expect(reasons).toEqual(["focus"]);

      await vi.advanceTimersByTimeAsync(21);
      expect(reasons).toEqual(["focus", "heartbeat"]);
    } finally {
      scheduler.dispose();
      vi.useRealTimers();
    }
  });

  it("lets the startup refresh own the first focus event", async () => {
    const workspace = createWorkspace(1);
    const configuration = new FakeConfiguration(workspace);
    const gitClient = new TrackingGitClient();
    const runtime = new WorkspaceRuntimeService(
      configuration,
      gitClient,
      new MemorySnapshotStore(),
      new FakeWatcher(),
      {
        autoRefresh: true,
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );

    await runtime.refreshStaleOnFocus();
    expect(configuration.rescanCount).toBe(0);
    expect(gitClient.calls).toHaveLength(0);

    await runtime.getState();
    const completed = await waitForState(
      runtime,
      (state) =>
        state.monitor.mode === "watching" &&
        state.snapshots.length === 1 &&
        state.snapshots.every(
          (snapshot) =>
            !snapshot.stale && !snapshot.refreshPending
        )
    );

    expect(configuration.rescanCount).toBe(1);
    expect(completed.operations).toHaveLength(0);
    await runtime.dispose();
  });

  it("refreshes only a stale selected target on focus without adding operation history", async () => {
    const workspace = createWorkspace(3);
    const gitClient = new TrackingGitClient();
    let now = "2026-09-04T12:00:00.000Z";
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      gitClient,
      new MemorySnapshotStore(),
      new FakeWatcher(),
      {
        autoRefresh: false,
        selectedTargetHeartbeatIntervalMs: 0,
        clock: () => now
      }
    );

    await runtime.requestWorkspaceRefresh("manual");
    const initial = await waitForState(
      runtime,
      (state) =>
        state.operations.some(
          (operation) =>
            operation.kind === "scan" &&
            operation.state === "succeeded"
        )
    );
    const initialOperationIds = initial.operations.map(
      (operation) => operation.id
    );
    gitClient.calls.length = 0;
    now = "2026-09-04T12:01:00.000Z";

    await runtime.refreshStaleOnFocus();
    await waitForCondition(() => gitClient.calls.length === 1);
    const completed = await runtime.getState();

    expect(gitClient.calls).toEqual([
      "C:\\root\\repository-0"
    ]);
    expect(
      completed.operations.map((operation) => operation.id)
    ).toEqual(initialOperationIds);
    await runtime.dispose();
  });

  it("merges repeated background failures and keeps raw paths out of operation history", async () => {
    const workspace = createWorkspace(1);
    const watcher = new FakeWatcher();
    const diagnostics: WorkspaceRefreshDiagnostic[] = [];
    let failReads = false;
    const gitClient = new TrackingGitClient(async () => {
      if (failReads) {
        throw new GitError(
          "COMMAND_FAILED",
          "git status failed in C:\\Users\\secret\\repository"
        );
      }
    });
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      gitClient,
      new MemorySnapshotStore(),
      watcher,
      {
        autoRefresh: false,
        currentTargetDebounceMs: 1,
        selectedTargetHeartbeatIntervalMs: 0,
        onDiagnostic: (diagnostic) => {
          diagnostics.push(diagnostic);
        },
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );

    await runtime.requestWorkspaceRefresh("manual");
    await waitForState(
      runtime,
      (state) =>
        state.operations.some(
          (operation) =>
            operation.kind === "scan" &&
            operation.state === "succeeded"
        )
    );
    failReads = true;
    const target = workspace.selectedTarget as RepositoryTarget;

    watcher.emit(target);
    const first = await waitForState(
      runtime,
      (state) =>
        state.operations.some(
          (operation) =>
            operation.kind === "status" &&
            operation.state === "failed"
        )
    );
    const failure = first.operations.find(
      (operation) =>
        operation.kind === "status" &&
        operation.state === "failed"
    );

    watcher.emit(target);
    await waitForCondition(() => gitClient.calls.length >= 3);
    const repeated = await runtime.getState();
    const failures = repeated.operations.filter(
      (operation) =>
        operation.kind === "status" &&
        operation.state === "failed"
    );

    expect(failures).toHaveLength(1);
    expect(failures[0]?.id).toBe(failure?.id);
    expect(failures[0]?.failed).toBe(1);
    expect(failures[0]?.message).not.toContain(
      "C:\\Users\\secret"
    );
    await waitForCondition(() =>
      diagnostics.some(
        (diagnostic) =>
          diagnostic.name === "workspace.refresh-failed"
      )
    );
    expect(JSON.stringify(diagnostics)).not.toContain(
      "C:\\Users\\secret"
    );
    expect(JSON.stringify(diagnostics)).not.toContain(
      "repository-0"
    );
    await runtime.dispose();
  });

  it("serializes mutations for one Worktree and refreshes the preserved snapshot after each write", async () => {
    const workspace = createWorkspace(1);
    const target =
      workspace.selectedTarget as RepositoryTarget;
    const gitClient = new TrackingGitClient();
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      gitClient,
      new MemorySnapshotStore([
        createCachedSnapshot(target)
      ]),
      new FakeWatcher(),
      {
        autoRefresh: false,
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );
    await runtime.getState();
    const order: string[] = [];
    let releaseFirst!: () => void;
    const firstGate = new Promise<void>((resolve) => {
      releaseFirst = resolve;
    });

    const first = runtime.runWorktreeMutation(
      target,
      "stage",
      async (path) => {
        order.push(`first-start:${path}`);
        await firstGate;
        order.push("first-end");
        return "first-result";
      }
    );
    const second = runtime.runWorktreeMutation(
      target,
      "unstage",
      async (path) => {
        order.push(`second-start:${path}`);
        order.push("second-end");
        return "second-result";
      }
    );

    const pending = await waitForState(
      runtime,
      (state) =>
        state.snapshots[0]?.refreshPending === true &&
        state.operations.some(
          (operation) =>
            operation.kind === "stage" &&
            operation.state === "running"
        ) &&
        state.operations.some(
          (operation) =>
            operation.kind === "unstage" &&
            operation.state === "queued"
        )
    );

    expect(pending.snapshots[0]).toMatchObject({
      head: "cached",
      refreshPending: true
    });
    expect(order).toEqual([
      "first-start:C:\\root\\repository-0"
    ]);

    releaseFirst();
    const [firstResult, secondResult] = await Promise.all([
      first,
      second
    ]);
    const completed = await runtime.getState();

    expect(firstResult.result).toBe("first-result");
    expect(secondResult.result).toBe("second-result");
    expect(order).toEqual([
      "first-start:C:\\root\\repository-0",
      "first-end",
      "second-start:C:\\root\\repository-0",
      "second-end"
    ]);
    expect(
      completed.operations
        .filter(
          (operation) =>
            operation.kind === "stage" ||
            operation.kind === "unstage"
        )
        .map((operation) => operation.state)
    ).toEqual(["succeeded", "succeeded"]);
    expect(completed.snapshots[0]).toMatchObject({
      refreshPending: false,
      stale: false
    });
    expect(gitClient.calls).toHaveLength(2);
    await runtime.dispose();
  });

  it("refreshes repository state after a failed mutation", async () => {
    const workspace = createWorkspace(1);
    const target =
      workspace.selectedTarget as RepositoryTarget;
    const gitClient = new TrackingGitClient();
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      gitClient,
      new MemorySnapshotStore([
        createCachedSnapshot(target)
      ]),
      new FakeWatcher(),
      {
        autoRefresh: false,
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );
    await runtime.getState();

    await expect(
      runtime.runWorktreeMutation(
        target,
        "commit",
        async () => {
          throw new Error("Commit hook rejected the message.");
        }
      )
    ).rejects.toThrow("Commit hook rejected the message.");

    const completed = await runtime.getState();
    expect(completed.operations[0]).toMatchObject({
      kind: "commit",
      state: "failed",
      failed: 1
    });
    expect(completed.snapshots[0]).toMatchObject({
      refreshPending: false,
      stale: false
    });
    expect(gitClient.calls).toHaveLength(1);
    await runtime.dispose();
  });

  it("keeps partial completion visible in operation history after a failed batch", async () => {
    const workspace = createWorkspace(1);
    const target = workspace.selectedTarget as RepositoryTarget;
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace), new TrackingGitClient(),
      new MemorySnapshotStore([createCachedSnapshot(target)]), new FakeWatcher(),
      { autoRefresh: false }
    );
    try {
      await expect(runtime.runWorktreeMutation(target, "discard", async () => {
        throw new GitError("COMMAND_FAILED", "后续批次失败。", { completedPathCount: 201 });
      })).rejects.toMatchObject({ details: { completedPathCount: 201 } });
      const state = await runtime.getState();
      expect(state.operations[0]?.state).toBe("failed");
      expect(state.operations[0]?.message).toContain("此前已处理 201 个路径");
      expect(state.snapshots[0]?.refreshPending).toBe(false);
    } finally {
      await runtime.dispose();
    }
  });

  it.each(["stage", "switch-branch"] as const)(
    "stops automatic Fetch for %s while waiting for its process to exit",
    async (kind) => {
      const workspace = createWorkspace(1);
      const target = workspace.selectedTarget as RepositoryTarget;
      const runtime = new WorkspaceRuntimeService(
        new FakeConfiguration(workspace), new TrackingGitClient(),
        new MemorySnapshotStore([createCachedSnapshot(target)]), new FakeWatcher(),
        { autoRefresh: false, selectedTargetHeartbeatIntervalMs: 0 }
      );
      let release!: () => void;
      const processExit = new Promise<void>(resolve => { release = resolve; });
      let aborted = false;
      let foregroundStarted = false;
      let localWrite: Promise<unknown> | undefined;
      try {
        await runtime.getState();
        const fetch = await runtime.queueRepositoryOperation(target, "fetch", async (_path, signal) => {
          signal.addEventListener("abort", () => { aborted = true; }, { once: true });
          await processExit;
          if (signal.aborted) throw new GitError("COMMAND_CANCELLED", "自动 Fetch 已停止。");
        }, { background: true });
        await waitForState(runtime, state => state.operations.some(item =>
          item.id === fetch.operationId && item.state === "running" && item.background));
        if (kind === "stage") {
          localWrite = runtime.runWorktreeMutation(target, kind, async () => { foregroundStarted = true; });
        } else {
          await runtime.queueRepositoryOperation(target, kind, async () => { foregroundStarted = true; });
        }
        await waitForState(runtime, state => state.operations.some(item =>
          item.id === fetch.operationId && item.state === "cancelling"));
        expect(aborted).toBe(true);
        expect(foregroundStarted).toBe(false);
        release();
        await localWrite;
        await waitForState(runtime, state => state.operations.some(item =>
          item.kind === kind && item.state === "succeeded"));
        expect(foregroundStarted).toBe(true);
      } finally {
        release();
        await localWrite;
        await runtime.dispose();
      }
    }
  );

  it.each(["running", "completed"] as const)(
    "lets a foreground write run before deferred Fetch refreshes of other Worktrees (Fetch %s)",
    async fetchState => {
    const workspace = createWorkspace(2);
    const target = workspace.selectedTarget as RepositoryTarget;
    const other = { ...workspace.groups[0]!.targets[1]!, repositoryId: target.repositoryId };
    workspace.groups[0]!.targets[1] = other;
    workspace.worktrees[1]!.repositoryId = target.repositoryId;
    workspace.worktrees[1]!.isPrimary = false;
    workspace.worktrees[1]!.gitDir = `${workspace.repositories[0]!.commonDir}\\worktrees\\other`;
    workspace.repositories[0]!.worktreeIds.push(other.worktreeId);
    workspace.repositories = [workspace.repositories[0]!];
    let blockOther = false;
    let otherStarted = false;
    let releaseOther!: () => void;
    const otherGate = new Promise<void>(resolve => { releaseOther = resolve; });
    let releaseWrite!: () => void;
    const writeGate = new Promise<void>(resolve => { releaseWrite = resolve; });
    let networkStarted!: () => void;
    const networkReady = new Promise<void>(resolve => { networkStarted = resolve; });
    let startWrite!: () => void;
    const writeStarted = new Promise<void>(resolve => { startWrite = resolve; });
    let behind = 0;
    const git = new TrackingGitClient(async (_index, path) => {
      if (blockOther && path.endsWith("1")) {
        otherStarted = true;
        await otherGate;
      }
    });
    const read = git.readRepositorySnapshot.bind(git);
    vi.spyOn(git, "readRepositorySnapshot").mockImplementation(async (...args) => ({
      ...await read(...args), behind
    }));
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace), git, new MemorySnapshotStore(), new FakeWatcher(),
      {
        autoRefresh: false, selectedTargetHeartbeatIntervalMs: 0,
        currentTargetDebounceMs: 100, backgroundTargetDebounceMs: 100,
        currentTargetMinIntervalMs: 0, backgroundTargetMinIntervalMs: 0
      }
    );
    let writing: Promise<unknown> | undefined;
    try {
      await runtime.requestWorkspaceRefresh("manual");
      await waitForState(runtime, state => state.monitor.mode === "watching" &&
        state.snapshots.length === 2 && state.snapshots.every(snapshot => !snapshot.refreshPending));
      blockOther = true;
      const fetch = await runtime.queueRepositoryOperation(target, "fetch", async (_path, signal) => {
        behind = 2;
        networkStarted();
        if (fetchState === "completed") return;
        await new Promise<void>((_resolve, reject) => signal.addEventListener("abort", () =>
          reject(new GitError("COMMAND_CANCELLED", "Fetch 已停止。")), { once: true }));
      }, { background: true });
      await networkReady;
      if (fetchState === "completed") {
        await waitForState(runtime, state => state.operations.some(item =>
          item.id === fetch.operationId && item.state === "succeeded"));
        await new Promise(resolve => setTimeout(resolve, 0));
      }
      writing = runtime.runWorktreeMutation(target, "stage", async () => {
        startWrite();
        await writeGate;
      });
      await resolveWithin(writeStarted, 500);
      expect(otherStarted).toBe(false);
      if (fetchState === "completed") {
        // Let the deferred timer run while a foreground writer owns the queue.
        await new Promise(resolve => setTimeout(resolve, 150));
        expect(otherStarted).toBe(false);
      }
      releaseWrite();
      await writing;
      await waitForCondition(() => otherStarted);
      releaseOther();
      const settled = await waitForState(runtime, state => state.snapshots.every(snapshot =>
        snapshot.behind === 2 && !snapshot.refreshPending));
      expect(settled.snapshots).toHaveLength(2);
      expect(git.calls).toHaveLength(4);
    } finally {
      releaseWrite();
      releaseOther();
      await writing;
      await runtime.dispose();
    }
  });

  it.each(["succeeded", "failed", "cancelled"] as const)(
    "refreshes remote status in the background after automatic Fetch is %s",
    async outcome => {
      const workspace = createWorkspace(1);
      const target = workspace.selectedTarget as RepositoryTarget;
      let behind = 0;
      const git = new TrackingGitClient();
      const read = git.readRepositorySnapshot.bind(git);
      vi.spyOn(git, "readRepositorySnapshot").mockImplementation(async (...args) => ({
        ...await read(...args), behind
      }));
      const runtime = new WorkspaceRuntimeService(
        new FakeConfiguration(workspace), git, new MemorySnapshotStore(), new FakeWatcher(),
        { autoRefresh: false, selectedTargetHeartbeatIntervalMs: 0, currentTargetDebounceMs: 10, currentTargetMinIntervalMs: 0 }
      );
      try {
        await runtime.requestWorkspaceRefresh("manual");
        const initial = await waitForState(runtime, state => state.monitor.mode === "watching" &&
          state.snapshots.length === 1 && !state.snapshots[0]!.refreshPending);
        const operation = await runtime.queueRepositoryOperation(target, "fetch", async () => {
          behind = 3;
          if (outcome !== "succeeded") throw new GitError(
            outcome === "cancelled" ? "COMMAND_CANCELLED" : "COMMAND_FAILED", "Fetch 未全部完成。"
          );
        }, { background: true });
        await waitForState(runtime, state => state.operations.some(item =>
          item.id === operation.operationId && item.state === outcome));
        const refreshed = await waitForState(runtime, state => state.snapshots[0]?.behind === 3 &&
          !state.snapshots[0].refreshPending);
        expect(refreshed.snapshots[0]?.changesRevision).toBe(initial.snapshots[0]?.changesRevision);
        expect(git.calls).toHaveLength(2);
      } finally {
        await runtime.dispose();
      }
    }
  );

  it("cancels a queued local mutation without releasing the earlier writer", async () => {
    const workspace = createWorkspace(1);
    const target = workspace.selectedTarget as RepositoryTarget;
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace), new TrackingGitClient(),
      new MemorySnapshotStore([createCachedSnapshot(target)]), new FakeWatcher(),
      { autoRefresh: false, selectedTargetHeartbeatIntervalMs: 0 }
    );
    await runtime.getState();
    let release!: () => void;
    const gate = new Promise<void>(resolve => { release = resolve; });
    const first = runtime.runWorktreeMutation(target, "commit", async () => gate);
    let cancelledStarted = false;
    const second = runtime.runWorktreeMutation(target, "unstage", async () => { cancelledStarted = true; });
    const rejection = expect(second).rejects.toMatchObject({ code: "COMMAND_CANCELLED" });
    try {
      const pending = await waitForState(runtime, state =>
        state.operations.some(item => item.kind === "unstage" && item.state === "queued"));
      await runtime.cancelOperation(pending.operations.find(item => item.kind === "unstage")!.id);
      await rejection;
      let lastStarted = false;
      const last = runtime.runWorktreeMutation(target, "stage", async () => { lastStarted = true; });
      await waitForState(runtime, state => state.operations.some(item => item.kind === "stage" && item.state === "queued"));
      expect(cancelledStarted).toBe(false);
      expect(lastStarted).toBe(false);
      release();
      await first;
      await last;
      expect(lastStarted).toBe(true);
    } finally {
      release();
      await first;
      await runtime.dispose();
    }
  });

  it("queues repository operations behind local writes for the same repository", async () => {
    const workspace = createWorkspace(1);
    const target =
      workspace.selectedTarget as RepositoryTarget;
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      new MemorySnapshotStore([
        createCachedSnapshot(target)
      ]),
      new FakeWatcher(),
      {
        autoRefresh: false,
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );
    await runtime.getState();
    let releaseWrite!: () => void;
    const writeGate = new Promise<void>((resolve) => {
      releaseWrite = resolve;
    });
    const order: string[] = [];
    const write = runtime.runWorktreeMutation(
      target,
      "commit",
      async () => {
        order.push("write-start");
        await writeGate;
        order.push("write-end");
      }
    );
    const accepted = await runtime.queueRepositoryOperation(
      target,
      "fetch",
      async () => {
        order.push("fetch-start");
      }
    );

    await waitForState(
      runtime,
      (state) =>
        state.operations.some(
          (operation) =>
            operation.id === accepted.operationId &&
            operation.state === "queued"
        )
    );
    expect(order).toEqual(["write-start"]);

    releaseWrite();
    await write;
    const completed = await waitForState(
      runtime,
      (state) =>
        state.operations.some(
          (operation) =>
            operation.id === accepted.operationId &&
            operation.state === "succeeded"
        )
    );

    expect(order).toEqual([
      "write-start",
      "write-end",
      "fetch-start"
    ]);
    expect(
      completed.operations.find(
        (operation) => operation.id === accepted.operationId
      )
    ).toMatchObject({
      kind: "fetch",
      scope: "repository",
      state: "succeeded"
    });
    await runtime.dispose();
  });

  it("retains every active operation while trimming only terminal history", async () => {
    const workspace = createWorkspace(1);
    const target =
      workspace.selectedTarget as RepositoryTarget;
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      new MemorySnapshotStore([
        createCachedSnapshot(target)
      ]),
      new FakeWatcher(),
      {
        autoRefresh: false,
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );
    await runtime.getState();
    let releaseFirst!: () => void;
    const firstGate = new Promise<void>((resolve) => {
      releaseFirst = resolve;
    });
    const acceptedIds: string[] = [];

    for (let index = 0; index < 31; index += 1) {
      const accepted = await runtime.queueRepositoryOperation(
        target,
        "fetch",
        index === 0
          ? async () => firstGate
          : async () => undefined
      );
      acceptedIds.push(accepted.operationId);
    }

    const crowded = await runtime.getState();
    expect(crowded.operations).toHaveLength(31);
    expect(
      acceptedIds.every((operationId) =>
        crowded.operations.some(
          (operation) => operation.id === operationId
        )
      )
    ).toBe(true);

    releaseFirst();
    await waitForState(
      runtime,
      (state) =>
        acceptedIds.every((operationId) =>
          state.operations.some(
            (operation) =>
              operation.id === operationId &&
              operation.state === "succeeded"
          )
        )
    );

    const next = await runtime.queueRepositoryOperation(
      target,
      "fetch",
      async () => undefined
    );
    const trimmed = await waitForState(
      runtime,
      (state) =>
        state.operations.some(
          (operation) =>
            operation.id === next.operationId &&
            operation.state === "succeeded"
        )
    );
    expect(trimmed.operations).toHaveLength(30);
    expect(
      trimmed.operations.some(
        (operation) => operation.id === acceptedIds[0]
      )
    ).toBe(false);
    await runtime.dispose();
  });

  it("rescans topology after a successful worktree operation and refreshes the new targets", async () => {
    const workspace = createWorkspace(1);
    const rescannedWorkspace =
      addLinkedWorktree(workspace);
    const target =
      workspace.selectedTarget as RepositoryTarget;
    const configuration = new FakeConfiguration(workspace);
    configuration.nextRescanWorkspace =
      rescannedWorkspace;
    const gitClient = new TrackingGitClient();
    const runtime = new WorkspaceRuntimeService(
      configuration,
      gitClient,
      new MemorySnapshotStore(),
      new FakeWatcher(),
      {
        autoRefresh: false,
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );

    const accepted = await runtime.queueRepositoryOperation(
      target,
      "worktree-create",
      async () => undefined,
      { refreshTopology: true }
    );
    const completed = await waitForState(
      runtime,
      (state) =>
        state.operations.some(
          (operation) =>
            operation.id === accepted.operationId &&
            operation.state === "succeeded"
        )
    );
    const operation = completed.operations.find(
      (candidate) =>
        candidate.id === accepted.operationId
    );

    expect(configuration.rescanCount).toBe(1);
    expect(completed.workspace.worktrees).toHaveLength(2);
    expect(completed.snapshots).toHaveLength(2);
    expect(operation).toMatchObject({
      kind: "worktree-create",
      state: "succeeded",
      succeeded: 1
    });
    expect(operation?.targetIds).toEqual(
      expect.arrayContaining([
        "repository-0:worktree-0",
        "repository-0:worktree-linked"
      ])
    );
    await runtime.dispose();
  });

  it("falls back to a current repository Worktree when the queued target was removed", async () => {
    const rescannedWorkspace = createWorkspace(1);
    const workspace = addLinkedWorktree(rescannedWorkspace);
    const primaryTarget =
      workspace.selectedTarget as RepositoryTarget;
    const linkedTarget: RepositoryTarget = {
      repositoryId: "repository-0",
      worktreeId: "worktree-linked"
    };
    const configuration = new FakeConfiguration(workspace);
    configuration.nextRescanWorkspace =
      rescannedWorkspace;
    const runtime = new WorkspaceRuntimeService(
      configuration,
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      new FakeWatcher(),
      {
        autoRefresh: false,
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );
    let releaseFirst!: () => void;
    const firstGate = new Promise<void>((resolve) => {
      releaseFirst = resolve;
    });
    const fallbackPaths: string[] = [];

    const first = await runtime.queueRepositoryOperation(
      primaryTarget,
      "worktree-remove",
      async () => firstGate,
      { refreshTopology: true }
    );
    const second = await runtime.queueRepositoryOperation(
      linkedTarget,
      "worktree-remove",
      async (path) => {
        fallbackPaths.push(path);
      },
      {
        allowTargetFallback: true,
        operationTargets: [linkedTarget]
      }
    );

    releaseFirst();
    const completed = await waitForState(
      runtime,
      (state) =>
        [first.operationId, second.operationId].every(
          (operationId) =>
            state.operations.some(
              (operation) =>
                operation.id === operationId &&
                operation.state === "succeeded"
            )
        )
    );

    expect(completed.workspace.worktrees).toHaveLength(1);
    expect(
      completed.operations.find(
        (operation) => operation.id === second.operationId
      )?.targetIds
    ).toEqual(["repository-0:worktree-linked"]);

    const queuedAfterRemoval =
      await runtime.queueRepositoryOperation(
        linkedTarget,
        "worktree-remove",
        async (path) => {
          fallbackPaths.push(path);
        },
        { allowTargetFallback: true }
      );
    await waitForState(
      runtime,
      (state) =>
        state.operations.some(
          (operation) =>
            operation.id ===
              queuedAfterRemoval.operationId &&
            operation.state === "succeeded"
        )
    );
    expect(fallbackPaths).toEqual([
      "C:\\root\\repository-0",
      "C:\\root\\repository-0"
    ]);
    await runtime.dispose();
  });

  it("keeps a successful Git result successful when topology rescan reports a warning", async () => {
    const workspace = createWorkspace(1);
    const target =
      workspace.selectedTarget as RepositoryTarget;
    const configuration = new FakeConfiguration(workspace);
    configuration.rescanError = new Error(
      "Topology store unavailable."
    );
    const runtime = new WorkspaceRuntimeService(
      configuration,
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      new FakeWatcher(),
      {
        autoRefresh: false,
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );

    const accepted = await runtime.queueRepositoryOperation(
      target,
      "worktree-move",
      async () => undefined,
      { refreshTopology: true }
    );
    const completed = await waitForState(
      runtime,
      (state) =>
        state.operations.some(
          (operation) =>
            operation.id === accepted.operationId &&
            operation.state === "succeeded"
        )
    );

    expect(configuration.rescanCount).toBe(1);
    expect(
      completed.operations.find(
        (operation) =>
          operation.id === accepted.operationId
      )
    ).toMatchObject({
      state: "succeeded",
      succeeded: 1,
      failed: 0,
      message: expect.stringContaining(
        "拓扑刷新有警告"
      )
    });
    await runtime.dispose();
  });

  it("still rescans topology after a worktree command fails because Git may have partially changed it", async () => {
    const workspace = createWorkspace(1);
    const rescannedWorkspace =
      addLinkedWorktree(workspace);
    const target =
      workspace.selectedTarget as RepositoryTarget;
    const configuration = new FakeConfiguration(workspace);
    configuration.nextRescanWorkspace =
      rescannedWorkspace;
    const runtime = new WorkspaceRuntimeService(
      configuration,
      new TrackingGitClient(),
      new MemorySnapshotStore(),
      new FakeWatcher(),
      {
        autoRefresh: false,
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );

    const accepted = await runtime.queueRepositoryOperation(
      target,
      "worktree-remove",
      async () => {
        throw new GitError(
          "COMMAND_FAILED",
          "Worktree removal stopped after updating metadata."
        );
      },
      { refreshTopology: true }
    );
    const completed = await waitForState(
      runtime,
      (state) =>
        state.operations.some(
          (operation) =>
            operation.id === accepted.operationId &&
            operation.state === "failed"
        )
    );

    expect(configuration.rescanCount).toBe(1);
    expect(completed.workspace.worktrees).toHaveLength(2);
    expect(
      completed.operations.find(
        (operation) =>
          operation.id === accepted.operationId
      )
    ).toMatchObject({
      state: "failed",
      failed: 1
    });
    await runtime.dispose();
  });

  it.each([false, true])(
    "preserves a command failure when cancellation arrives during recovery refresh (topology: %s)",
    async (refreshTopology) => {
      const workspace = createWorkspace(1);
      const target = workspace.selectedTarget as RepositoryTarget;
      let releaseRefresh!: () => void;
      const refreshGate = new Promise<void>((resolve) => {
        releaseRefresh = resolve;
      });
      let refreshStarted = false;
      const runtime = new WorkspaceRuntimeService(
        new FakeConfiguration(workspace),
        new TrackingGitClient(async () => {
          refreshStarted = true;
          await refreshGate;
        }),
        new MemorySnapshotStore([createCachedSnapshot(target)]),
        new FakeWatcher(),
        { autoRefresh: false }
      );
      try {
        await runtime.getState();
        const accepted = await runtime.queueRepositoryOperation(
          target,
          refreshTopology ? "worktree-remove" : "push",
          async () => {
            throw new GitError("COMMAND_FAILED", "Original Git operation failed.");
          },
          { refreshTopology }
        );
        await vi.waitFor(() => expect(refreshStarted).toBe(true));
        await runtime.cancelOperation(accepted.operationId);
        releaseRefresh();
        const completed = await waitForState(runtime, (state) =>
          state.operations.some((operation) =>
            operation.id === accepted.operationId &&
            ["failed", "cancelled"].includes(operation.state)
          )
        );
        expect(completed.operations.find((operation) =>
          operation.id === accepted.operationId
        )).toMatchObject({
          state: "failed",
          failed: 1,
          message: expect.stringContaining("Original Git operation failed.")
        });
        const retry = await runtime.queueRepositoryOperation(
          target, "fetch", async () => undefined
        );
        await waitForState(runtime, (state) =>
          state.operations.some((operation) =>
            operation.id === retry.operationId && operation.state === "succeeded"
          )
        );
      } finally {
        releaseRefresh();
        await runtime.dispose();
      }
    }
  );

  it("cancels a running repository operation through its AbortSignal", async () => {
    const workspace = createWorkspace(1);
    const target =
      workspace.selectedTarget as RepositoryTarget;
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      new MemorySnapshotStore([
        createCachedSnapshot(target)
      ]),
      new FakeWatcher(),
      {
        autoRefresh: false,
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );
    await runtime.getState();
    const accepted = await runtime.queueRepositoryOperation(
      target,
      "push",
      async (_path, signal) =>
        new Promise<void>((_resolve, reject) => {
          signal.addEventListener(
            "abort",
            () =>
              reject(
                new GitError(
                  "COMMAND_CANCELLED",
                  "Push cancelled."
                )
              ),
            { once: true }
          );
        })
    );

    await waitForState(
      runtime,
      (state) =>
        state.operations.some(
          (operation) =>
            operation.id === accepted.operationId &&
            operation.state === "running"
        )
    );
    await runtime.cancelOperation(accepted.operationId);
    const completed = await waitForState(
      runtime,
      (state) =>
        state.operations.some(
          (operation) =>
            operation.id === accepted.operationId &&
            operation.state === "cancelled"
        )
    );

    expect(
      completed.operations.find(
        (operation) => operation.id === accepted.operationId
      )
    ).toMatchObject({
      state: "cancelled",
      failed: 0,
      progress: 1
    });
    expect(completed.snapshots[0]).toMatchObject({
      refreshPending: false,
      stale: false
    });
    await runtime.dispose();
  });

  it("cancels a queued repository operation without waiting for its blocker", async () => {
    const workspace = createWorkspace(1);
    const target =
      workspace.selectedTarget as RepositoryTarget;
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      new MemorySnapshotStore([
        createCachedSnapshot(target)
      ]),
      new FakeWatcher(),
      {
        autoRefresh: false,
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );
    await runtime.getState();
    let releaseWrite!: () => void;
    const writeGate = new Promise<void>((resolve) => {
      releaseWrite = resolve;
    });
    let repositoryActionStarted = false;
    const write = runtime.runWorktreeMutation(
      target,
      "commit",
      async () => {
        await writeGate;
      }
    );
    const accepted = await runtime.queueRepositoryOperation(
      target,
      "fetch",
      async () => {
        repositoryActionStarted = true;
      }
    );

    await waitForState(
      runtime,
      (state) =>
        state.operations.some(
          (operation) =>
            operation.kind === "commit" &&
            operation.state === "running"
        ) &&
        state.operations.some(
          (operation) =>
            operation.id === accepted.operationId &&
            operation.state === "queued"
        )
    );
    await runtime.cancelOperation(accepted.operationId);

    let cancelled: WorkspaceRuntimeState;
    try {
      cancelled = await resolveWithin(
        waitForState(
          runtime,
          (state) =>
            state.operations.some(
              (operation) =>
                operation.id === accepted.operationId &&
                operation.state === "cancelled"
            )
        ),
        500
      );
    } finally {
      releaseWrite();
      await write;
    }

    expect(
      cancelled.operations.find(
        (operation) => operation.id === accepted.operationId
      )
    ).toMatchObject({
      state: "cancelled",
      failed: 0,
      progress: 1
    });
    expect(repositoryActionStarted).toBe(false);
    await runtime.dispose();
  });

  it("keeps upstream repository serialization after cancelling a queued operation", async () => {
    const workspace = createWorkspace(1);
    const target =
      workspace.selectedTarget as RepositoryTarget;
    const runtime = new WorkspaceRuntimeService(
      new FakeConfiguration(workspace),
      new TrackingGitClient(),
      new MemorySnapshotStore([
        createCachedSnapshot(target)
      ]),
      new FakeWatcher(),
      {
        autoRefresh: false,
        clock: () => "2026-09-04T12:00:00.000Z"
      }
    );
    await runtime.getState();
    let releaseRepositoryOperation!: () => void;
    const repositoryOperationGate = new Promise<void>(
      (resolve) => {
        releaseRepositoryOperation = resolve;
      }
    );
    let cancelledActionStarted = false;
    let worktreeActionStarted = false;
    const running = await runtime.queueRepositoryOperation(
      target,
      "fetch",
      async () => {
        await repositoryOperationGate;
      }
    );
    const cancelled = await runtime.queueRepositoryOperation(
      target,
      "push",
      async () => {
        cancelledActionStarted = true;
      }
    );

    await waitForState(
      runtime,
      (state) =>
        state.operations.some(
          (operation) =>
            operation.id === running.operationId &&
            operation.state === "running"
        ) &&
        state.operations.some(
          (operation) =>
            operation.id === cancelled.operationId &&
            operation.state === "queued"
        )
    );
    await runtime.cancelOperation(cancelled.operationId);
    await resolveWithin(
      waitForState(
        runtime,
        (state) =>
          state.operations.some(
            (operation) =>
              operation.id === cancelled.operationId &&
              operation.state === "cancelled"
          )
      ),
      500
    );
    await new Promise((resolve) => setTimeout(resolve, 0));

    const worktreeMutation = runtime.runWorktreeMutation(
      target,
      "stage",
      async () => {
        worktreeActionStarted = true;
      }
    );
    await new Promise((resolve) => setTimeout(resolve, 25));
    const startedBeforeRelease = worktreeActionStarted;

    releaseRepositoryOperation();
    await worktreeMutation;
    await waitForState(
      runtime,
      (state) =>
        state.operations.some(
          (operation) =>
            operation.id === running.operationId &&
            operation.state === "succeeded"
        )
    );

    expect(startedBeforeRelease).toBe(false);
    expect(cancelledActionStarted).toBe(false);
    await runtime.dispose();
  });
});

class FakeConfiguration implements WorkspaceConfigurationService {
  #workspace: Workspace;
  rescanCount = 0;
  nextRescanWorkspace: Workspace | undefined;
  rescanError: Error | undefined;

  constructor(workspace: Workspace) {
    this.#workspace = structuredClone(workspace);
  }

  async getCurrent(): Promise<Workspace> {
    return structuredClone(this.#workspace);
  }

  async rescan(): Promise<Workspace> {
    this.rescanCount += 1;
    if (this.rescanError) {
      throw this.rescanError;
    }
    if (this.nextRescanWorkspace) {
      this.#workspace = structuredClone(
        this.nextRescanWorkspace
      );
    }
    return structuredClone(this.#workspace);
  }

  async excludeRepository(): Promise<Workspace> {
    return structuredClone(this.#workspace);
  }

  async setGroupCollapsed(): Promise<Workspace> {
    return structuredClone(this.#workspace);
  }

  async selectTarget(
    target: RepositoryTarget
  ): Promise<Workspace> {
    this.#workspace = {
      ...this.#workspace,
      selectedTarget: target
    };
    return structuredClone(this.#workspace);
  }
}

class FailingOnceConfiguration extends FakeConfiguration {
  getCurrentCalls = 0;

  override async getCurrent(): Promise<Workspace> {
    this.getCurrentCalls += 1;
    if (this.getCurrentCalls === 1) {
      throw new Error(
        "Configuration is temporarily unavailable."
      );
    }
    return super.getCurrent();
  }
}

class DeferredSummaryConfiguration extends FakeConfiguration {
  #nextRescanGate: DeferredGate | undefined;
  #nextSummaryGate: DeferredGate | undefined;

  deferNextRescan(): DeferredGate {
    if (this.#nextRescanGate) {
      throw new Error("A Workspace rescan is already deferred.");
    }
    const gate = new DeferredGate();
    this.#nextRescanGate = gate;
    return gate;
  }

  deferNextSummary(): DeferredGate {
    if (this.#nextSummaryGate) {
      throw new Error("A Workspace summary read is already deferred.");
    }
    const gate = new DeferredGate();
    this.#nextSummaryGate = gate;
    return gate;
  }

  override async rescan(): Promise<Workspace> {
    const gate = this.#nextRescanGate;
    if (gate) {
      this.#nextRescanGate = undefined;
      await gate.wait();
    }
    return super.rescan();
  }

  async listWorkspaces() {
    const gate = this.#nextSummaryGate;
    if (gate) {
      this.#nextSummaryGate = undefined;
      await gate.wait();
    }
    const workspace = await this.getCurrent();
    return [
      {
        id: workspace.id,
        name: workspace.name,
        updatedAt: workspace.updatedAt
      }
    ];
  }
}

class DeferredGate {
  readonly started: Promise<void>;
  readonly #released: Promise<void>;
  #markStarted!: () => void;
  #release!: () => void;

  constructor() {
    this.started = new Promise<void>((resolve) => {
      this.#markStarted = resolve;
    });
    this.#released = new Promise<void>((resolve) => {
      this.#release = resolve;
    });
  }

  release(): void {
    this.#release();
  }

  async wait(): Promise<void> {
    this.#markStarted();
    await this.#released;
  }
}

class SwitchingConfiguration
  implements WorkspaceConfigurationService
{
  readonly #workspaces: Map<string, Workspace>;
  #activeWorkspaceId: string;

  constructor(workspaces: Workspace[]) {
    this.#workspaces = new Map(
      workspaces.map((workspace) => [
        workspace.id,
        structuredClone(workspace)
      ])
    );
    this.#activeWorkspaceId =
      workspaces[0]?.id ?? "missing";
  }

  async getCurrent(): Promise<Workspace> {
    return structuredClone(this.#active());
  }

  async listWorkspaces() {
    return [...this.#workspaces.values()].map(
      ({ id, name, updatedAt }) => ({
        id,
        name,
        updatedAt
      })
    );
  }

  async switchWorkspace(
    workspaceId: string
  ): Promise<Workspace> {
    if (!this.#workspaces.has(workspaceId)) {
      throw new Error("Workspace not found.");
    }
    this.#activeWorkspaceId = workspaceId;
    return this.getCurrent();
  }

  async rescan(): Promise<Workspace> {
    return this.getCurrent();
  }

  async excludeRepository(): Promise<Workspace> {
    return this.getCurrent();
  }

  async setGroupCollapsed(): Promise<Workspace> {
    return this.getCurrent();
  }

  async selectTarget(
    target: RepositoryTarget
  ): Promise<Workspace> {
    const workspace = this.#active();
    workspace.selectedTarget = target;
    return structuredClone(workspace);
  }

  #active(): Workspace {
    const workspace = this.#workspaces.get(
      this.#activeWorkspaceId
    );
    if (!workspace) {
      throw new Error("Active Workspace is unavailable.");
    }
    return workspace;
  }
}

class BlockingRescanSwitchingConfiguration
  extends SwitchingConfiguration
{
  rescanStarted = false;
  rescanAborted = false;

  override async rescan(
    signal?: AbortSignal
  ): Promise<Workspace> {
    this.rescanStarted = true;
    await new Promise<void>((_resolve, reject) => {
      const cancel = () => {
        this.rescanAborted = true;
        reject(
          new WorkspaceError(
            "SCAN_CANCELLED",
            "Workspace scan cancelled."
          )
        );
      };
      if (signal?.aborted) {
        cancel();
        return;
      }
      signal?.addEventListener("abort", cancel, {
        once: true
      });
    });
    return super.rescan();
  }
}

class TrackingGitClient implements GitClient {
  active = 0;
  maxActive = 0;
  calls: string[] = [];
  priorities: Array<GitReadOptions["priority"]> = [];

  constructor(
    readonly beforeRead?: (
      callIndex: number,
      path: string,
      options?: ReadRepositorySnapshotOptions
    ) => Promise<void>,
    readonly changes: RepositorySnapshot["changes"] = []
  ) {}

  async getEnvironment(
    _options?: GitReadOptions
  ): Promise<GitEnvironment> {
    throw new Error("Not used.");
  }

  async readRepositorySnapshot(
    path: string,
    options?: ReadRepositorySnapshotOptions
  ): Promise<RepositorySnapshot> {
    this.active += 1;
    this.maxActive = Math.max(this.maxActive, this.active);
    const callIndex = this.calls.length;
    this.calls.push(path);
    this.priorities.push(options?.priority);
    try {
      await this.beforeRead?.(callIndex, path, options);
      await new Promise((resolve) => setTimeout(resolve, 25));
      return {
        branch: "main",
        head: path,
        ahead: 0,
        behind: 0,
        staged: path.endsWith("1") ? 1 : 0,
        unstaged: this.changes.length,
        untracked: 0,
        conflicted: 0,
        changes: structuredClone(this.changes),
        refreshedAt: "2026-09-04T12:00:00.000Z"
      };
    } finally {
      this.active -= 1;
    }
  }

  async readRepositoryDiff(): Promise<never> {
    throw new Error("Not used.");
  }

  async readCommitHistory(): Promise<never> {
    throw new Error("Not used.");
  }

  async readCommitDetails(): Promise<never> {
    throw new Error("Not used.");
  }

  async readBranches(): Promise<never> {
    throw new Error("Not used.");
  }

  async inspectRepository(
    _path: string,
    _options?: InspectRepositoryOptions
  ): Promise<RepositoryInspection> {
    throw new Error("Not used.");
  }
}

class MemorySnapshotStore implements RepositorySnapshotStore {
  readonly #initial: RepositoryStatusSnapshot[];
  saved: RepositoryStatusSnapshot[] = [];

  constructor(initial: RepositoryStatusSnapshot[] = []) {
    this.#initial = structuredClone(initial);
  }

  async load(): Promise<RepositoryStatusSnapshot[]> {
    return structuredClone(this.#initial);
  }

  async save(
    _workspaceId: string,
    snapshots: RepositoryStatusSnapshot[]
  ): Promise<void> {
    this.saved = structuredClone(snapshots);
  }
}

class WorkspaceScopedMemorySnapshotStore
  implements RepositorySnapshotStore
{
  readonly #snapshots: Map<
    string,
    RepositoryStatusSnapshot[]
  >;

  constructor(
    snapshots: Record<string, RepositoryStatusSnapshot[]>
  ) {
    this.#snapshots = new Map(
      Object.entries(snapshots).map(
        ([workspaceId, values]) => [
          workspaceId,
          structuredClone(values)
        ]
      )
    );
  }

  async load(
    workspaceId: string
  ): Promise<RepositoryStatusSnapshot[]> {
    return structuredClone(
      this.#snapshots.get(workspaceId) ?? []
    );
  }

  async save(
    workspaceId: string,
    snapshots: RepositoryStatusSnapshot[]
  ): Promise<void> {
    this.#snapshots.set(
      workspaceId,
      structuredClone(snapshots)
    );
  }
}

class TrackingSnapshotStore
  implements RepositorySnapshotStore
{
  active = 0;
  maxActive = 0;
  saveCalls = 0;

  async load(): Promise<RepositoryStatusSnapshot[]> {
    return [];
  }

  async save(): Promise<void> {
    this.active += 1;
    this.maxActive = Math.max(this.maxActive, this.active);
    this.saveCalls += 1;
    await new Promise((resolve) => setTimeout(resolve, 20));
    this.active -= 1;
  }

  reset(): void {
    this.active = 0;
    this.maxActive = 0;
    this.saveCalls = 0;
  }
}

class FailingOnceSnapshotStore
  implements RepositorySnapshotStore
{
  saveCalls = 0;
  saved: RepositoryStatusSnapshot[] = [];

  async load(): Promise<RepositoryStatusSnapshot[]> {
    return [];
  }

  async save(
    _workspaceId: string,
    snapshots: RepositoryStatusSnapshot[]
  ): Promise<void> {
    this.saveCalls += 1;
    if (this.saveCalls === 1) {
      throw new Error("Snapshot store is temporarily unavailable.");
    }
    this.saved = structuredClone(snapshots);
  }
}

class FailingLoadSnapshotStore
  implements RepositorySnapshotStore
{
  saveCalls = 0;

  async load(): Promise<RepositoryStatusSnapshot[]> {
    throw new Error("Snapshot cache is temporarily unavailable.");
  }

  async save(): Promise<void> {
    this.saveCalls += 1;
  }
}

class MemoryOperationStore
  implements WorkspaceOperationStore
{
  readonly #initial: WorkspaceOperation[];
  saved: WorkspaceOperation[] = [];

  constructor(initial: WorkspaceOperation[] = []) {
    this.#initial = structuredClone(initial);
  }

  async load(): Promise<WorkspaceOperation[]> {
    return structuredClone(this.#initial);
  }

  async save(
    _workspaceId: string,
    operations: WorkspaceOperation[]
  ): Promise<void> {
    this.saved = structuredClone(operations);
  }
}

class WorkspaceScopedMemoryOperationStore
  implements WorkspaceOperationStore
{
  readonly #operations: Map<string, WorkspaceOperation[]>;

  constructor(
    operations: Record<string, WorkspaceOperation[]>
  ) {
    this.#operations = new Map(
      Object.entries(operations).map(
        ([workspaceId, values]) => [
          workspaceId,
          structuredClone(values)
        ]
      )
    );
  }

  async load(
    workspaceId: string
  ): Promise<WorkspaceOperation[]> {
    return structuredClone(
      this.#operations.get(workspaceId) ?? []
    );
  }

  async save(
    workspaceId: string,
    operations: WorkspaceOperation[]
  ): Promise<void> {
    this.#operations.set(
      workspaceId,
      structuredClone(operations)
    );
  }
}

class FakeWatcher implements WorkspaceWatcher {
  #registrations: WorkspaceWatchRegistration[] = [];
  #onChange:
    | ((event: WorkspaceWatchEvent) => void)
    | undefined;

  async watch(
    registrations: WorkspaceWatchRegistration[],
    onChange: (event: WorkspaceWatchEvent) => void
  ): Promise<WorkspaceWatchHandle> {
    this.#registrations = registrations;
    this.#onChange = onChange;
    return {
      close: () => {
        this.#registrations = [];
        this.#onChange = undefined;
      }
    };
  }

  get registrations(): WorkspaceWatchRegistration[] {
    return structuredClone(this.#registrations);
  }

  emit(target: RepositoryTarget): void {
    const registration = this.#registrations.find(
      (candidate) =>
        candidate.target.repositoryId === target.repositoryId &&
        candidate.target.worktreeId === target.worktreeId
    );

    if (registration) {
      this.#onChange?.({
        path: registration.path,
        target
      });
    }
  }

  emitPath(path: string, target: RepositoryTarget): void {
    this.#onChange?.({ path, target });
  }
}

class RacingWatcher implements WorkspaceWatcher {
  watchCalls = 0;
  activeHandles = 0;
  closedHandles = 0;

  async watch(): Promise<WorkspaceWatchHandle> {
    this.watchCalls += 1;
    const call = this.watchCalls;
    if (call === 1) {
      await new Promise((resolve) => setTimeout(resolve, 40));
    }
    this.activeHandles += 1;
    let closed = false;
    return {
      close: () => {
        if (!closed) {
          closed = true;
          this.activeHandles -= 1;
          this.closedHandles += 1;
        }
      }
    };
  }
}

class FailingWatcher implements WorkspaceWatcher {
  async watch(): Promise<WorkspaceWatchHandle> {
    throw new Error("Watcher unavailable.");
  }
}

function createWorkspace(count: number): Workspace {
  const targets = Array.from({ length: count }, (_, index) => ({
    repositoryId: `repository-${index}`,
    worktreeId: `worktree-${index}`
  }));
  return {
    schemaVersion: 2,
    id: "workspace",
    name: "Workspace",
    path: "C:\\root",
    canonicalPath: "c:\\root",
    excludes: [],
    groups: [
      {
        id: "group",
        name: "原/根仓库",
        targets,
        collapsed: false
      }
    ],
    scanIssues: [],
    lastScannedAt: "2026-09-04T11:00:00.000Z",
    repositories: targets.map((target, index) => ({
      id: target.repositoryId,
      name: `repository-${index}`,
      commonDir: `C:\\root\\repository-${index}\\.git`,
      canonicalCommonDir: `c:\\root\\repository-${index}\\.git`,
      primaryWorktreeId: target.worktreeId,
      worktreeIds: [target.worktreeId]
    })),
    worktrees: targets.map((target, index) => ({
      id: target.worktreeId,
      repositoryId: target.repositoryId,
      name: `repository-${index}`,
      path: `C:\\root\\repository-${index}`,
      canonicalPath: `c:\\root\\repository-${index}`,
      gitDir: `C:\\root\\repository-${index}\\.git`,
      head: `head-${index}`,
      branch: "main",
      isPrimary: true,
      isBare: false,
      isDetached: false,
      isLocked: false,
      isPrunable: false
    })),
    selectedTarget: targets[0] as RepositoryTarget,
    updatedAt: "2026-09-04T11:00:00.000Z"
  };
}

function createNestedRepositoriesWorkspace(): Workspace {
  const workspace = createWorkspace(2);
  const rootRepository = workspace.repositories[0];
  const childRepository = workspace.repositories[1];
  const rootWorktree = workspace.worktrees[0];
  const childWorktree = workspace.worktrees[1];
  if (
    !rootRepository ||
    !childRepository ||
    !rootWorktree ||
    !childWorktree
  ) {
    throw new Error("Workspace fixture is incomplete.");
  }

  rootRepository.commonDir = "C:\\root\\.git";
  rootRepository.canonicalCommonDir = "c:\\root\\.git";
  rootWorktree.path = "C:\\root";
  rootWorktree.canonicalPath = "c:\\root";
  rootWorktree.gitDir = "C:\\root\\.git";

  childRepository.commonDir = "C:\\root\\child\\.git";
  childRepository.canonicalCommonDir =
    "c:\\root\\child\\.git";
  childWorktree.path = "C:\\root\\child";
  childWorktree.canonicalPath = "c:\\root\\child";
  childWorktree.gitDir = "C:\\root\\child\\.git";
  return workspace;
}

function repositoryTargetsMatch(
  left: RepositoryTarget,
  right: RepositoryTarget
): boolean {
  return (
    left.repositoryId === right.repositoryId &&
    left.worktreeId === right.worktreeId
  );
}

function addLinkedWorktree(workspace: Workspace): Workspace {
  const copy = structuredClone(workspace);
  const repository = copy.repositories[0];
  const target: RepositoryTarget = {
    repositoryId: "repository-0",
    worktreeId: "worktree-linked"
  };

  if (!repository) {
    throw new Error("Workspace fixture is incomplete.");
  }
  repository.worktreeIds.push(target.worktreeId);
  copy.groups[0]?.targets.push(target);
  copy.worktrees.push({
    id: target.worktreeId,
    repositoryId: target.repositoryId,
    name: "repository-0-linked",
    path: "C:\\root\\repository-0-linked",
    canonicalPath: "c:\\root\\repository-0-linked",
    gitDir:
      "C:\\root\\repository-0\\.git\\worktrees\\repository-0-linked",
    head: "head-linked",
    branch: "feature/linked",
    isPrimary: false,
    isBare: false,
    isDetached: false,
    isLocked: false,
    isPrunable: false
  });
  return copy;
}

function createCachedSnapshot(
  target: RepositoryTarget
): RepositoryStatusSnapshot {
  return {
    ...target,
    branch: "main",
    head: "cached",
    ahead: 0,
    behind: 0,
    staged: 0,
    unstaged: 0,
    untracked: 0,
    conflicted: 0,
    refreshPending: false,
    stale: false,
    refreshedAt: "2026-09-04T11:59:00.000Z"
  };
}

function completedOperation(id: string): WorkspaceOperation {
  return {
    id,
    kind: "scan",
    scope: "workspace",
    targetIds: [],
    state: "succeeded",
    progress: 1,
    succeeded: 1,
    failed: 0,
    message: "Workspace refreshed.",
    startedAt: "2026-09-20T11:00:00.000Z",
    finishedAt: "2026-09-20T11:01:00.000Z"
  };
}

async function waitForState(
  runtime: WorkspaceRuntimeService,
  predicate: (state: WorkspaceRuntimeState) => boolean
): Promise<WorkspaceRuntimeState> {
  const current = await runtime.getState();
  if (predicate(current)) {
    return current;
  }

  return new Promise<WorkspaceRuntimeState>((resolve, reject) => {
    const timeout = setTimeout(() => {
      unsubscribe();
      reject(new Error("Timed out waiting for runtime state."));
    }, 3_000);
    const unsubscribe = runtime.subscribe((state) => {
      if (predicate(state)) {
        clearTimeout(timeout);
        unsubscribe();
        resolve(state);
      }
    });
  });
}

function waitForEmittedState(
  runtime: WorkspaceRuntimeService,
  predicate: (state: WorkspaceRuntimeState) => boolean
): Promise<WorkspaceRuntimeState> {
  return new Promise<WorkspaceRuntimeState>((resolve, reject) => {
    const timeout = setTimeout(() => {
      unsubscribe();
      reject(new Error("Timed out waiting for emitted runtime state."));
    }, 3_000);
    const unsubscribe = runtime.subscribe((state) => {
      if (predicate(state)) {
        clearTimeout(timeout);
        unsubscribe();
        resolve(state);
      }
    });
  });
}

async function waitForCondition(
  predicate: () => boolean
): Promise<void> {
  const startedAt = Date.now();
  while (!predicate()) {
    if (Date.now() - startedAt > 3_000) {
      throw new Error("Timed out waiting for condition.");
    }
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
}

function resolveWithin<Result>(
  promise: Promise<Result>,
  timeoutMs: number
): Promise<Result> {
  return new Promise<Result>((resolve, reject) => {
    const timeout = setTimeout(
      () =>
        reject(
          new Error(
            `Operation did not finish within ${timeoutMs} ms.`
          )
        ),
      timeoutMs
    );
    void promise.then(
      (result) => {
        clearTimeout(timeout);
        resolve(result);
      },
      (error: unknown) => {
        clearTimeout(timeout);
        reject(error);
      }
    );
  });
}
