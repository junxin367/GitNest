import {
  memo,
  useCallback,
  useEffect,
  useRef,
  useState
} from "react";

import type {
  ExternalTerminalProfileDto,
  GitEnvironmentDto,
  GitReadErrorDto
} from "@gitnest/contracts";

import type { AppSettingsController } from "../../features/settings/useAppSettings";
import { Button } from "../../shared/ui/Button";
import { Icon, type IconName } from "../../shared/ui/Icon";
import { Input } from "../../shared/ui/Input";
import { Select } from "../../shared/ui/Select";
import { SkeletonBoundary } from "../../shared/ui/Skeleton";
import { Textarea } from "../../shared/ui/Textarea";
import { Toast, ToastViewport } from "../../shared/ui/Toast";
import { SettingsPage as AccountAuthSettings } from "./SettingsPage";

const THEME_PRESETS = [
  { id: "default-dark", name: "默认深色", accent: "#36c7b5", background: "#0d131b", text: "#e8eef6" },
  { id: "default-light", name: "默认浅色", accent: "#06736a", background: "#f2f5f8", text: "#1b2733" },
  { id: "tokyo-night", name: "Tokyo Night", accent: "#7aa2f7", background: "#1a1b26", text: "#c0caf5" },
  { id: "catppuccin", name: "Catppuccin", accent: "#cba6f7", background: "#1e1e2e", text: "#cdd6f4" },
  { id: "nord", name: "Nord", accent: "#88c0d0", background: "#2e3440", text: "#eceff4" },
  { id: "dracula", name: "Dracula", accent: "#bd93f9", background: "#282a36", text: "#f8f8f2" },
  { id: "gruvbox", name: "Gruvbox", accent: "#fabd2f", background: "#282828", text: "#ebdbb2" },
  { id: "solarized-light", name: "Solarized Light", accent: "#268bd2", background: "#fdf6e3", text: "#657b83" },
  { id: "monokai", name: "Monokai", accent: "#a6e22e", background: "#272822", text: "#f8f8f2" },
  { id: "one-dark", name: "One Dark", accent: "#61afef", background: "#282c34", text: "#abb2bf" },
  { id: "github-light", name: "GitHub Light", accent: "#0969da", background: "#ffffff", text: "#1f2328" },
  { id: "rose-pine", name: "Rosé Pine", accent: "#c4a7e7", background: "#191724", text: "#e0def4" }
] as const;

export type ApplicationSettingsSection =
  | "general"
  | "appearance"
  | "ai"
  | "git"
  | "account";

interface ApplicationSettingsPageProps {
  gitEnvironment: GitEnvironmentDto | null;
  terminalProfiles: ExternalTerminalProfileDto[];
  appSettings: AppSettingsController;
  initialSection?: ApplicationSettingsSection;
}

interface SettingsCardLink {
  id: string;
  label: string;
}

interface SettingsSectionDefinition {
  id: ApplicationSettingsSection;
  label: string;
  subtitle: string;
  icon: IconName;
  cards: SettingsCardLink[];
}

const GENERAL_SETTINGS_SECTION: SettingsSectionDefinition = {
  id: "general",
  label: "通用",
  subtitle: "应用行为与偏好",
  icon: "settings",
  cards: [
    { id: "settings-general-behavior", label: "应用行为" },
    { id: "settings-general-terminal", label: "默认终端" },
    { id: "settings-general-preferences", label: "当前偏好" }
  ]
};

const SETTINGS_SECTIONS: SettingsSectionDefinition[] = [
  GENERAL_SETTINGS_SECTION,
  {
    id: "appearance",
    label: "主题设置",
    subtitle: "外观与颜色",
    icon: "sparkle",
    cards: [
      { id: "settings-appearance-themes", label: "主题预览" },
      { id: "settings-appearance-colors", label: "自定义颜色" }
    ]
  },
  {
    id: "ai",
    label: "AI 提交信息",
    subtitle: "生成提交信息",
    icon: "sparkle",
    cards: [
      { id: "settings-ai-commit-message", label: "AI 提交信息" }
    ]
  },
  {
    id: "git",
    label: "Git",
    subtitle: "运行环境与同步策略",
    icon: "branch",
    cards: [
      { id: "settings-git-environment", label: "Git 运行环境" },
      { id: "settings-git-fetch", label: "远程检查策略" },
      { id: "settings-git-push", label: "Push 同步策略" }
    ]
  },
  {
    id: "account",
    label: "账号与认证",
    subtitle: "系统 Git 凭据",
    icon: "repository",
    cards: [
      { id: "settings-account-system", label: "系统 Git 认证" }
    ]
  }
];

function findSettingsSection(
  section: ApplicationSettingsSection
): SettingsSectionDefinition {
  return (
    SETTINGS_SECTIONS.find((item) => item.id === section) ??
    GENERAL_SETTINGS_SECTION
  );
}

export const ApplicationSettingsPage = memo(function ApplicationSettingsPage({
  gitEnvironment,
  terminalProfiles,
  appSettings,
  initialSection = "general"
}: ApplicationSettingsPageProps) {
  const initialSettingsSection = findSettingsSection(initialSection);
  const [section, setSection] =
    useState<ApplicationSettingsSection>(
      initialSettingsSection.id
    );
  const [settingsCard, setSettingsCard] = useState(
    initialSettingsSection.cards[0]?.id ?? ""
  );
  const [aiUrl, setAiUrl] = useState(
    appSettings.settings.ai.apiUrl
  );
  const [aiModel, setAiModel] = useState(
    appSettings.settings.ai.model
  );
  const [aiPrompt, setAiPrompt] = useState(
    appSettings.settings.ai.prompt
  );
  const [aiEnabled, setAiEnabled] = useState(
    appSettings.settings.ai.enabled
  );
  const [aiKey, setAiKey] = useState("");
  const [revealedAiKey, setRevealedAiKey] = useState<
    string | null
  >(null);
  const [aiKeyVisible, setAiKeyVisible] = useState(false);
  const [aiKeyLength, setAiKeyLength] = useState(0);
  const [aiKeyLoading, setAiKeyLoading] = useState(false);
  const [aiTesting, setAiTesting] = useState(false);
  const [aiFeedback, setAiFeedback] = useState<{
    title: string;
    message: string;
    tone: "success" | "error";
  } | null>(null);
  const aiDraftDirtyRef = useRef(false);
  const settingsScrollRef = useRef<HTMLDivElement>(null);
  const pendingSettingsCardScrollRef = useRef<string | null>(
    null
  );
  const programmaticSettingsCardRef = useRef<string | null>(null);
  const settingsScrollUnlockTimerRef = useRef<number | null>(
    null
  );
  const aiDraftVersionRef = useRef(0);
  const aiKeyReadGenerationRef = useRef(0);

  const scrollToSettingsCard = useCallback(
    (cardId: string) => {
      const scrollHost = settingsScrollRef.current;
      const target = document.getElementById(cardId);
      if (!scrollHost || !target || !scrollHost.contains(target)) {
        return;
      }
      if (settingsScrollUnlockTimerRef.current !== null) {
        window.clearTimeout(
          settingsScrollUnlockTimerRef.current
        );
      }
      programmaticSettingsCardRef.current = cardId;
      const releaseScrollTracking = () => {
        if (programmaticSettingsCardRef.current !== cardId) {
          return;
        }
        programmaticSettingsCardRef.current = null;
        if (settingsScrollUnlockTimerRef.current !== null) {
          window.clearTimeout(
            settingsScrollUnlockTimerRef.current
          );
          settingsScrollUnlockTimerRef.current = null;
        }
      };
      scrollHost.addEventListener(
        "scrollend",
        releaseScrollTracking,
        { once: true }
      );
      settingsScrollUnlockTimerRef.current = window.setTimeout(
        releaseScrollTracking,
        900
      );
      const reducedMotion =
        window.matchMedia?.(
          "(prefers-reduced-motion: reduce)"
        ).matches ?? false;
      target.scrollIntoView({
        behavior: reducedMotion ? "auto" : "smooth",
        block: "start"
      });
    },
    []
  );

  const selectSettingsCard = useCallback(
    (cardId: string) => {
      if (
        !findSettingsSection(section).cards.some(
          (card) => card.id === cardId
        )
      ) {
        return;
      }
      setSettingsCard(cardId);
      scrollToSettingsCard(cardId);
    },
    [scrollToSettingsCard, section]
  );

  const selectSettingsSection = useCallback(
    (nextSectionId: ApplicationSettingsSection) => {
      const nextSection = findSettingsSection(nextSectionId);
      const nextCardId = nextSection.cards[0]?.id ?? "";
      setSettingsCard(nextCardId);
      if (nextSection.id === section) {
        scrollToSettingsCard(nextCardId);
        return;
      }
      pendingSettingsCardScrollRef.current = nextCardId;
      setSection(nextSection.id);
    },
    [scrollToSettingsCard, section]
  );

  const syncSettingsCardFromScroll = useCallback(() => {
    const scrollHost = settingsScrollRef.current;
    if (
      !scrollHost ||
      programmaticSettingsCardRef.current !== null
    ) {
      return;
    }
    const cards = findSettingsSection(section).cards
      .map((card) => ({
        ...card,
        element: document.getElementById(card.id)
      }))
      .filter(
        (
          card
        ): card is SettingsCardLink & {
          element: HTMLElement;
        } =>
          card.element instanceof HTMLElement &&
          scrollHost.contains(card.element)
      );
    const firstCard = cards[0];
    if (!firstCard) {
      return;
    }

    const scrollHostTop =
      scrollHost.getBoundingClientRect().top;
    const activationLine =
      scrollHostTop +
      Math.min(
        120,
        Math.max(72, scrollHost.clientHeight * 0.18)
      );
    let nextCardId = firstCard.id;
    for (const card of cards) {
      if (
        card.element.getBoundingClientRect().top <=
        activationLine
      ) {
        nextCardId = card.id;
      }
    }
    const lastCard = cards[cards.length - 1];
    if (
      lastCard &&
      scrollHost.scrollHeight > scrollHost.clientHeight + 8 &&
      scrollHost.scrollHeight -
        scrollHost.scrollTop -
        scrollHost.clientHeight <=
      8
    ) {
      nextCardId = lastCard.id;
    }
    setSettingsCard((current) =>
      current === nextCardId ? current : nextCardId
    );
  }, [section]);

  useEffect(() => {
    const nextSection = findSettingsSection(initialSection);
    setSection(nextSection.id);
    setSettingsCard(nextSection.cards[0]?.id ?? "");
  }, [initialSection]);

  useEffect(() => {
    const pendingCardId =
      pendingSettingsCardScrollRef.current;
    if (!pendingCardId) {
      return;
    }
    pendingSettingsCardScrollRef.current = null;
    scrollToSettingsCard(pendingCardId);
  }, [scrollToSettingsCard, section]);

  useEffect(
    () => () => {
      if (settingsScrollUnlockTimerRef.current !== null) {
        window.clearTimeout(
          settingsScrollUnlockTimerRef.current
        );
      }
    },
    []
  );

  useEffect(() => {
    aiKeyReadGenerationRef.current += 1;
    setAiKeyLoading(false);
    if (aiDraftDirtyRef.current) {
      return;
    }
    setAiUrl(appSettings.settings.ai.apiUrl);
    setAiModel(appSettings.settings.ai.model);
    setAiPrompt(appSettings.settings.ai.prompt);
    setAiEnabled(appSettings.settings.ai.enabled);
    setAiKey("");
    setRevealedAiKey(null);
    setAiKeyVisible(false);
  }, [appSettings.settings.ai]);

  useEffect(() => {
    aiKeyReadGenerationRef.current += 1;
    setAiKeyLoading(false);
    if (section !== "ai") {
      setRevealedAiKey(null);
      setAiKeyVisible(false);
    }
    return () => {
      aiKeyReadGenerationRef.current += 1;
    };
  }, [section]);

  useEffect(() => {
    let active = true;
    if (!appSettings.settings.ai.apiKeyConfigured) {
      setAiKeyLength(0);
      return () => {
        active = false;
      };
    }
    void window.gitnest.settings
      .readAiApiKey({ reveal: false })
      .then((result) => {
        if (active && result.ok) {
          setAiKeyLength(result.value.length);
        }
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, [appSettings.settings.ai]);

  const markAiDraftDirty = () => {
    aiDraftDirtyRef.current = true;
    aiDraftVersionRef.current += 1;
    setAiFeedback(null);
  };

  const toggleAiKeyVisibility = async () => {
    const requestGeneration = ++aiKeyReadGenerationRef.current;
    const isCurrent = () =>
      requestGeneration === aiKeyReadGenerationRef.current;
    if (aiKeyVisible) {
      setAiKeyVisible(false);
      setRevealedAiKey(null);
      return;
    }
    if (
      aiKey ||
      !appSettings.settings.ai.apiKeyConfigured
    ) {
      setAiKeyVisible(true);
      return;
    }

    setAiKeyLoading(true);
    setAiFeedback(null);
    try {
      const result =
        await window.gitnest.settings.readAiApiKey({
          reveal: true
        });
      if (!isCurrent()) {
        return;
      }
      if (!result.ok) {
        setAiFeedback({
          title: "无法显示 API Key",
          message: formatAiSettingsError(result.error),
          tone: "error"
        });
        return;
      }
      if (result.value.apiKey === null) {
        setAiFeedback({
          title: "无法显示 API Key",
          message: "未找到已保存的 API Key。",
          tone: "error"
        });
        return;
      }
      setAiKeyLength(result.value.length);
      setRevealedAiKey(result.value.apiKey);
      setAiKeyVisible(true);
    } catch (reason) {
      if (!isCurrent()) {
        return;
      }
      setAiFeedback({
        title: "无法显示 API Key",
        message:
          reason instanceof Error
            ? reason.message
            : "读取 API Key 失败。",
        tone: "error"
      });
    } finally {
      if (isCurrent()) {
        setAiKeyLoading(false);
      }
    }
  };

  const saveAiSettings = async () => {
    const draftVersion = aiDraftVersionRef.current;
    const url = aiUrl.trim();
    const model = aiModel.trim();
    const prompt = aiPrompt.trim();
    if (aiEnabled && (!url || !model || !prompt)) {
      setAiFeedback({
        title: "AI 设置未保存",
        message:
          "启用 AI 提交信息前，请填写 API URL、模型和提示词。",
        tone: "error"
      });
      return;
    }

    const saved = await appSettings.update(
      {
        ai: {
          enabled: aiEnabled,
          apiUrl: url,
          model,
          prompt,
          ...(aiKey.trim() ? { apiKey: aiKey } : {})
        }
      },
      {
        notice: "AI 提交信息设置已保存。"
      }
    );
    if (saved) {
      if (draftVersion === aiDraftVersionRef.current) {
        aiDraftDirtyRef.current = false;
        setAiUrl(url);
        setAiModel(model);
        setAiPrompt(prompt);
        setAiKey("");
        setRevealedAiKey(null);
        setAiKeyVisible(false);
      }
      setAiFeedback(null);
    }
  };

  const testAiConnection = async () => {
    const draftVersion = aiDraftVersionRef.current;
    const url = aiUrl.trim();
    const model = aiModel.trim();
    if (!url || !model) {
      setAiFeedback({
        title: "无法测试 AI 连接",
        message: "请先填写 API URL 和模型。",
        tone: "error"
      });
      return;
    }
    if (
      !aiKey.trim() &&
      !appSettings.settings.ai.apiKeyConfigured
    ) {
      setAiFeedback({
        title: "无法测试 AI 连接",
        message: "请先填写 API Key。",
        tone: "error"
      });
      return;
    }

    setAiTesting(true);
    setAiFeedback(null);
    try {
      const result =
        await window.gitnest.ai.testConnection({
          apiUrl: url,
          model,
          ...(aiKey.trim() ? { apiKey: aiKey } : {})
        });
      if (draftVersion !== aiDraftVersionRef.current) {
        return;
      }
      if (!result.ok) {
        setAiFeedback({
          title: "AI 连接测试失败",
          message: formatAiSettingsError(result.error),
          tone: "error"
        });
        return;
      }
      setAiFeedback({
        title: "AI 连接测试成功",
        message: `${result.value.model} 已通过 ${result.value.endpoint} 返回兼容响应。`,
        tone: "success"
      });
    } catch (reason) {
      if (draftVersion !== aiDraftVersionRef.current) {
        return;
      }
      setAiFeedback({
        title: "AI 连接测试失败",
        message:
          reason instanceof Error
            ? reason.message
            : "无法连接 AI 服务。",
        tone: "error"
      });
    } finally {
      setAiTesting(false);
    }
  };

  const selectedTerminal =
    terminalProfiles.find(
      (profile) =>
        profile.kind ===
        appSettings.settings.general.defaultTerminalKind
    ) ?? terminalProfiles[0];
  const savedTerminalAvailable = terminalProfiles.some(
    (profile) =>
      profile.kind ===
      appSettings.settings.general.defaultTerminalKind
  );
  const aiKeyValue =
    revealedAiKey ??
    (aiKey ||
      (appSettings.settings.ai.apiKeyConfigured
        ? "*".repeat(aiKeyLength)
        : ""));
  const aiKeyReadOnly =
    appSettings.settings.ai.apiKeyConfigured &&
    revealedAiKey === null &&
    !aiKey;

  return (
    <SkeletonBoundary
      hasContent={appSettings.loaded}
      label="正在读取应用设置"
      loading={appSettings.loading}
      surfaceClassName="application-settings-skeleton"
    >
      {!appSettings.loaded && !appSettings.loading ? (
        <div className="page-scroll settings-page-scroll">
          <section className="page-heading">
            <div>
              <h1>设置</h1>
              <p>读取应用设置后即可查看和修改。</p>
            </div>
          </section>
          <div className="empty-state" role="alert">
            <span className="empty-state-icon">
              <Icon name="warning" size={20} />
            </span>
            <div>
              <strong>应用设置读取失败</strong>
              <p>{appSettings.error?.message ?? "尚未取得应用设置，请重新读取。"}</p>
              <Button
                disabled={appSettings.loading}
                onClick={() => void appSettings.reload()}
                size="small"
                type="button"
                variant="primary"
              >
                重新读取
              </Button>
            </div>
          </div>
        </div>
      ) : (
      <div
        className="page-scroll settings-page-scroll"
        onScroll={syncSettingsCardFromScroll}
        ref={settingsScrollRef}
      >
        <div className="application-settings-page">
        <ToastViewport>
          {appSettings.loaded && (appSettings.error || appSettings.notice) && (
            <Toast
              closeLabel="关闭设置提示"
              icon={appSettings.error ? "warning" : "check"}
              key="application-settings-feedback"
              message={
                appSettings.error?.message ??
                appSettings.notice ??
                ""
              }
              onClose={appSettings.clearFeedback}
              title={
                appSettings.error
                  ? "设置操作未完成"
                  : "设置已更新"
              }
              tone={appSettings.error ? "error" : "success"}
            />
          )}
          {aiFeedback && (
            <Toast
              closeLabel="关闭 AI 设置提示"
              icon={
                aiFeedback.tone === "error"
                  ? "warning"
                  : "sparkle"
              }
              key="ai-settings-feedback"
              message={aiFeedback.message}
              onClose={() => setAiFeedback(null)}
              title={aiFeedback.title}
              tone={aiFeedback.tone}
            />
          )}
        </ToastViewport>

        <div className="settings-layout">
          <aside className="settings-sidebar">
            <header className="page-heading">
              <div>
                <h1>设置</h1>
                <p>
                  管理应用行为、主题、AI、Git 同步策略以及系统认证。
                </p>
              </div>
            </header>
            <nav
              aria-label="设置分组"
              className="panel settings-nav"
            >
              <div className="settings-nav-label">GitNest</div>
              {SETTINGS_SECTIONS.map((item) => {
                const active = section === item.id;
                return (
                  <div
                    className={`settings-nav-group${
                      active ? " is-active" : ""
                    }`}
                    key={item.id}
                  >
                    <button
                      aria-controls={`settings-subnav-${item.id}`}
                      aria-current={active ? "page" : undefined}
                      aria-expanded={active}
                      className={`settings-nav-item${
                        active ? " active" : ""
                      }`}
                      onClick={() =>
                        selectSettingsSection(item.id)
                      }
                      type="button"
                    >
                      <Icon name={item.icon} size={16} />
                      <span className="settings-nav-item-copy">
                        <span className="settings-nav-item-title">
                          {item.label}
                        </span>
                        <span className="settings-nav-item-subtitle">
                          {item.subtitle}
                        </span>
                      </span>
                      <span
                        aria-hidden="true"
                        className="settings-nav-item-chevron"
                      >
                        <Icon name="chevron" size={14} />
                      </span>
                    </button>
                    {active && (
                      <div
                        aria-label={`${item.label}卡片`}
                        className="settings-nav-subnav"
                        id={`settings-subnav-${item.id}`}
                        role="group"
                      >
                        {item.cards.map((card) => (
                          <button
                            aria-current={
                              settingsCard === card.id
                                ? "location"
                                : undefined
                            }
                            className={`settings-nav-subitem${
                              settingsCard === card.id
                                ? " active"
                                : ""
                            }`}
                            key={card.id}
                            onClick={() =>
                              selectSettingsCard(card.id)
                            }
                            type="button"
                          >
                            {card.label}
                          </button>
                        ))}
                      </div>
                    )}
                  </div>
                );
              })}
            </nav>
          </aside>

          <section
            aria-live="polite"
            className="settings-content"
          >
            {section === "general" && (
              <>
                <SettingsCard
                  description="控制启动导航和关闭主窗口后的行为。"
                  id="settings-general-behavior"
                  title="应用行为"
                >
                  <div className="settings-option-grid">
                    <SettingsOption
                      active={
                        appSettings.settings.general
                          .closeBehavior === "tray"
                      }
                      description="关闭主窗口后继续在后台运行，可从系统托盘恢复。"
                      icon="minimize"
                      onClick={() =>
                        void appSettings.update({
                          general: {
                            closeBehavior: "tray"
                          }
                        })
                      }
                      title="最小化到托盘"
                    />
                    <SettingsOption
                      active={
                        appSettings.settings.general
                          .closeBehavior === "quit"
                      }
                      description="关闭主窗口时结束 GitNest 和正在运行的后台任务。"
                      icon="close"
                      onClick={() =>
                        void appSettings.update({
                          general: {
                            closeBehavior: "quit"
                          }
                        })
                      }
                      title="退出应用"
                    />
                  </div>
                  <SettingsToggle
                    checked={
                      appSettings.settings.general.restoreLastView
                    }
                    description="重新打开 GitNest 时恢复最近使用的 Workspace 或仓库页签；设置页和操作中心不会成为启动落点。"
                    disabled={appSettings.saving}
                    label="记住上次打开的视图"
                    onChange={(restoreLastView) =>
                      void appSettings.update({
                        general: { restoreLastView }
                      })
                    }
                  />
                </SettingsCard>

                <SettingsCard
                  badge={`${terminalProfiles.length} 个可用`}
                  description="左侧活动栏的终端入口会使用这里解析出的默认终端。"
                  id="settings-general-terminal"
                  title="默认终端"
                >
                  <Select<ExternalTerminalProfileDto["kind"]>
                    ariaLabel="选择默认终端"
                    disabled={
                      appSettings.saving ||
                      terminalProfiles.length === 0
                    }
                    label="默认终端"
                    menuAriaLabel="默认终端选项"
                    onChange={(defaultTerminalKind) =>
                      void appSettings.update({
                        general: { defaultTerminalKind }
                      })
                    }
                    options={terminalProfiles.map((profile) => ({
                      label: profile.label,
                      leading: <Icon name="terminal" size={14} />,
                      value: profile.kind
                    }))}
                    placeholder="没有可用终端"
                    size="medium"
                    value={selectedTerminal?.kind}
                  />
                  {appSettings.settings.general
                    .defaultTerminalKind &&
                    !savedTerminalAvailable &&
                    selectedTerminal && (
                      <p className="settings-inline-warning">
                        已保存的终端当前不可用，暂时回退到{" "}
                        {selectedTerminal.label}；原选择会被保留。
                      </p>
                    )}
                </SettingsCard>

                <SettingsCard
                  description="按类别查看当前差异与提交偏好。"
                  id="settings-general-preferences"
                  title="当前偏好"
                >
                  <div className="settings-preference-groups">
                    <section
                      aria-labelledby="diff-preference-title"
                      className="settings-preference-group"
                    >
                      <div className="settings-preference-group-header">
                        <Icon name="fileCode" size={14} />
                        <h3
                          className="settings-preference-group-title"
                          id="diff-preference-title"
                        >
                          差异查看
                        </h3>
                      </div>
                      <dl className="detail-list settings-preference-list">
                        <Detail
                          label="Diff 布局"
                          value={
                            appSettings.settings.diff.layout ===
                            "split"
                              ? "并排"
                              : "统一"
                          }
                        />
                        <Detail
                          label="自动换行"
                          value={
                            appSettings.settings.diff.wrap
                              ? "开启"
                              : "关闭"
                          }
                        />
                      </dl>
                    </section>

                    <section
                      aria-labelledby="commit-preference-title"
                      className="settings-preference-group"
                    >
                      <div className="settings-preference-group-header">
                        <Icon name="commit" size={14} />
                        <h3
                          className="settings-preference-group-title"
                          id="commit-preference-title"
                        >
                          提交体验
                        </h3>
                      </div>
                      <dl className="detail-list settings-preference-list">
                        <Detail
                          label="提交区域高度"
                          value={`${appSettings.settings.diff.commitPanelHeight}px`}
                        />
                      </dl>
                    </section>
                  </div>
                </SettingsCard>
              </>
            )}

            {section === "appearance" && (
              <>
                <SettingsCard
                  description="选择一套喜欢的配色方案，或自定义界面强调色与背景色。"
                  id="settings-appearance-themes"
                  title="主题预览"
                >
                  <div className="settings-theme-presets">
                    {THEME_PRESETS.map((preset) => (
                      <button
                        className={`settings-theme-preset${
                          appSettings.settings.appearance.uiColor === preset.accent &&
                          appSettings.settings.appearance.backgroundColor === preset.background
                            ? " active"
                            : ""
                        }`}
                        key={preset.id}
                        onClick={() =>
                          void appSettings.update({
                            appearance: {
                              uiColor: preset.accent,
                              backgroundColor: preset.background
                            }
                          })
                        }
                        type="button"
                      >
                        <span
                          className="settings-theme-preview"
                          style={{ background: preset.background }}
                        >
                          <span
                            className="settings-theme-preview-bar"
                            style={{ background: preset.accent }}
                          />
                          <span
                            className="settings-theme-preview-text"
                            style={{ background: preset.text }}
                          />
                          <span
                            className="settings-theme-preview-text short"
                            style={{ background: preset.text, opacity: 0.6 }}
                          />
                        </span>
                        <span className="settings-theme-name">{preset.name}</span>
                      </button>
                    ))}
                  </div>
                </SettingsCard>

                <SettingsCard
                  description="自定义 GitNest 的主题颜色，用于按钮、选中状态、焦点、导航标记以及背景。"
                  id="settings-appearance-colors"
                  title="自定义颜色"
                >
                  <div className="settings-color-control">
                    <label htmlFor="settings-ui-color">强调色</label>
                    <div className="settings-color-control-actions">
                      <input
                        aria-label="选择界面颜色"
                        className="settings-color-input"
                        id="settings-ui-color"
                        onChange={(event) =>
                          void appSettings.update({
                            appearance: {
                              uiColor: event.currentTarget.value
                            }
                          })
                        }
                        type="color"
                        value={
                          appSettings.settings.appearance.uiColor ??
                          (appSettings.settings.appearance.theme ===
                          "light"
                            ? "#06736a"
                            : "#36c7b5")
                        }
                      />
                      <code>
                        {appSettings.settings.appearance.uiColor ??
                          "跟随当前主题"}
                      </code>
                      <Button
                        disabled={
                          appSettings.saving ||
                          !appSettings.settings.appearance.uiColor
                        }
                        onClick={() =>
                          void appSettings.update({
                            appearance: { uiColor: null }
                          })
                        }
                        size="small"
                        type="button"
                      >
                        恢复默认
                      </Button>
                    </div>
                  </div>
                  <div className="settings-color-control">
                    <label htmlFor="settings-bg-color">背景色</label>
                    <div className="settings-color-control-actions">
                      <input
                        aria-label="选择背景颜色"
                        className="settings-color-input"
                        id="settings-bg-color"
                        onChange={(event) =>
                          void appSettings.update({
                            appearance: {
                              backgroundColor: event.currentTarget.value
                            }
                          })
                        }
                        type="color"
                        value={
                          appSettings.settings.appearance.backgroundColor ??
                          (appSettings.settings.appearance.theme ===
                          "light"
                            ? "#f2f5f8"
                            : "#0d131b")
                        }
                      />
                      <code>
                        {appSettings.settings.appearance.backgroundColor ??
                          "跟随当前主题"}
                      </code>
                      <Button
                        disabled={
                          appSettings.saving ||
                          !appSettings.settings.appearance.backgroundColor
                        }
                        onClick={() =>
                          void appSettings.update({
                            appearance: { backgroundColor: null }
                          })
                        }
                        size="small"
                        type="button"
                      >
                        恢复默认
                      </Button>
                    </div>
                  </div>
                </SettingsCard>
              </>
            )}

            {section === "ai" && (
              <>
                <SettingsCard
                  action={
                    <button
                      aria-label="启用 AI 提交信息"
                      aria-pressed={aiEnabled}
                      className={`settings-switch${
                        aiEnabled ? " active" : ""
                      }`}
                      onClick={() => {
                        markAiDraftDirty();
                        setAiEnabled((enabled) => !enabled);
                      }}
                      type="button"
                    >
                      <span className="settings-switch-thumb" />
                    </button>
                  }
                  description="根据当前提交范围生成提交信息，结果仍由你确认后提交。"
                  id="settings-ai-commit-message"
                  title="AI 提交信息"
                >
                  <div className="settings-ai-field-grid">
                    <Input
                      autoComplete="url"
                      fullWidth
                      id="ai-api-url"
                      label="API URL"
                      maxLength={2048}
                      onChange={(event) => {
                        markAiDraftDirty();
                        setAiUrl(event.target.value);
                      }}
                      placeholder="https://api.example.com/v1"
                      spellCheck={false}
                      value={aiUrl}
                    />
                    <Input
                      autoComplete="off"
                      fullWidth
                      id="ai-model"
                      label="模型"
                      maxLength={256}
                      onChange={(event) => {
                        markAiDraftDirty();
                        setAiModel(event.target.value);
                      }}
                      placeholder="gpt-4.1-mini"
                      spellCheck={false}
                      value={aiModel}
                    />
                  </div>
                  <Input
                    autoComplete="new-password"
                    fullWidth
                    helpText={
                      appSettings.settings.ai.apiKeyConfigured
                        ? "已有 Key 保存在 Windows 安全存储。"
                        : "Key 将通过 Windows 安全存储加密保存，不会写入 app-settings.json。"
                    }
                    id="ai-api-key"
                    label="API Key"
                    maxLength={8192}
                    onChange={(event) => {
                      markAiDraftDirty();
                      setRevealedAiKey(null);
                      setAiKey(event.target.value);
                    }}
                    placeholder={
                      appSettings.settings.ai.apiKeyConfigured
                        ? "已保存"
                        : "输入 API Key"
                    }
                    readOnly={aiKeyReadOnly}
                    spellCheck={false}
                    trailing={
                      <Button
                        aria-busy={aiKeyLoading}
                        aria-label={
                          aiKeyVisible
                            ? "隐藏 API Key"
                            : "显示 API Key"
                        }
                        aria-pressed={aiKeyVisible}
                        className="gn-input__action"
                        disabled={aiKeyLoading}
                        onClick={() =>
                          void toggleAiKeyVisibility()
                        }
                        title={
                          aiKeyVisible
                            ? "隐藏 API Key"
                            : "显示 API Key"
                        }
                        type="button"
                        variant="unstyled"
                      >
                        <Icon name="eye" size={14} />
                      </Button>
                    }
                    type={aiKeyVisible ? "text" : "password"}
                    value={aiKeyValue}
                  />
                  <Textarea
                    fullWidth
                    id="ai-commit-prompt"
                    label="提交信息提示词"
                    maxLength={12000}
                    onChange={(event) => {
                      markAiDraftDirty();
                      setAiPrompt(event.target.value);
                    }}
                    placeholder="告诉 AI 如何根据变更生成提交信息。"
                    rows={7}
                    value={aiPrompt}
                  />
                  <p className="settings-field-help">
                    可填写基础地址或完整的
                    `/chat/completions` 地址；基础地址会自动补全端点。
                  </p>
                  <div className="settings-ai-actions">
                    <div className="settings-ai-actions-buttons">
                      <Button
                        aria-busy={aiTesting}
                        disabled={
                          aiTesting || appSettings.saving
                        }
                        onClick={() => void testAiConnection()}
                        size="small"
                        type="button"
                      >
                        <Icon
                          name={aiTesting ? "refresh" : "check"}
                        />
                        {aiTesting ? "测试中…" : "测试连接"}
                      </Button>
                      <Button
                        aria-busy={appSettings.saving}
                        disabled={
                          aiTesting || appSettings.saving
                        }
                        onClick={() => void saveAiSettings()}
                        size="small"
                        type="button"
                        variant="primary"
                      >
                        <Icon name="check" />
                        保存 AI 设置
                      </Button>
                    </div>
                  </div>
                </SettingsCard>
              </>
            )}

            {section === "git" && (
              <>
                <SettingsCard
                  badge={gitEnvironment ? "可用" : "不可用"}
                  badgeIcon={
                    gitEnvironment ? "check" : "warning"
                  }
                  badgeTone={gitEnvironment ? "green" : "red"}
                  description="查看当前 Git 版本与运行环境。"
                  id="settings-git-environment"
                  title="Git 运行环境"
                >
                  <div className="settings-info-grid">
                    <div className="settings-info-item">
                      <span className="settings-info-label">
                        Git 版本
                      </span>
                      <span
                        className="settings-info-value"
                        title={
                          gitEnvironment?.version ?? "未检测"
                        }
                      >
                        {gitEnvironment?.version ?? "未检测"}
                      </span>
                    </div>
                    <div className="settings-info-item">
                      <span className="settings-info-label">
                        执行文件
                      </span>
                      <span
                        className="settings-info-value"
                        title={
                          gitEnvironment?.executablePath ??
                          "不可用"
                        }
                      >
                        {gitEnvironment?.executablePath ?? "不可用"}
                      </span>
                    </div>
                  </div>
                </SettingsCard>

                <SettingsCard
                  description="同步远程分支，并自动清理远程已删除的分支引用。"
                  id="settings-git-fetch"
                  title="远程检查策略"
                >
                  <div className="settings-option-grid">
                    <SettingsOption
                      active={appSettings.settings.git.autoFetch !== false}
                      description="打开或切换仓库时自动获取，随后每 5 分钟更新当前仓库的所有远程。后台失败时保留已有数据。"
                      icon="refresh"
                      onClick={() =>
                        void appSettings.update({
                          git: { autoFetch: true, fetchMode: "manual" }
                        })
                      }
                      title="自动 Fetch（推荐）"
                    />
                    <SettingsOption
                      active={
                        appSettings.settings.git.autoFetch === false &&
                        appSettings.settings.git.fetchMode ===
                        "manual"
                      }
                      description="点击 Fetch 时同步远程分支，并清理远程已删除的分支引用。"
                      icon="download"
                      onClick={() =>
                        void appSettings.update({
                          git: { autoFetch: false, fetchMode: "manual" }
                        })
                      }
                      title="手动 Fetch"
                    />
                    <SettingsOption
                      active={
                        appSettings.settings.git.autoFetch === false &&
                        appSettings.settings.git.fetchMode ===
                        "startup"
                      }
                      description="每次启动且 Workspace 加载完成后，对全部仓库执行一次 Fetch，并清理失效的远程分支引用。"
                      icon="refresh"
                      onClick={() =>
                        void appSettings.update({
                          git: { autoFetch: false, fetchMode: "startup" }
                        })
                      }
                      title="启动时检查"
                    />
                  </div>
                  <div className="settings-safety-note">
                    <Icon name="check" size={15} />
                    <div>
                      <strong>仅更新远程跟踪引用</strong>
                      <p>
                        远程检查会保留本地分支、标签和未提交改动，不会自动 Pull、Merge 或 Rebase。
                      </p>
                    </div>
                  </div>
                </SettingsCard>

                <SettingsCard
                  description="当 Push 发现远程分支已有更新时，先按这里的策略同步，再继续 Push。"
                  id="settings-git-push"
                  title="Push 同步策略"
                >
                  <div className="settings-option-grid">
                    <SettingsOption
                      active={
                        appSettings.settings.git.pushStrategy ===
                        "rebase"
                      }
                      description="将本地提交重新应用到远程更新之后，保持线性历史。"
                      icon="branch"
                      onClick={() =>
                        void appSettings.update({
                          git: { pushStrategy: "rebase" }
                        })
                      }
                      title="Rebase"
                    />
                    <SettingsOption
                      active={
                        appSettings.settings.git.pushStrategy ===
                        "merge"
                      }
                      description="将远程更新合并到当前分支，必要时生成 Merge 提交。"
                      icon="branch"
                      onClick={() =>
                        void appSettings.update({
                          git: { pushStrategy: "merge" }
                        })
                      }
                      title="Merge"
                    />
                  </div>
                </SettingsCard>
              </>
            )}

            {section === "account" && (
              <AccountAuthSettings
                cardId="settings-account-system"
                embedded
                gitEnvironment={gitEnvironment}
                terminalProfiles={terminalProfiles}
              />
            )}
          </section>
        </div>
      </div>

      </div>
      )}
    </SkeletonBoundary>
  );
});

function SettingsCard({
  title,
  description,
  id,
  badge,
  badgeIcon,
  badgeTone = "neutral",
  action,
  children
}: {
  title: string;
  description: string;
  id?: string;
  badge?: string;
  badgeIcon?: IconName;
  badgeTone?: "neutral" | "blue" | "green" | "yellow" | "red";
  action?: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <article className="panel settings-card" id={id}>
      <header className="settings-card-header">
        <div>
          <div className="settings-card-title">{title}</div>
          <div className="settings-card-description">
            {description}
          </div>
        </div>
        {action}
        {badge && (
          <span className={`status-pill ${badgeTone}`}>
            {badgeIcon && <Icon name={badgeIcon} size={12} />}
            {badge}
          </span>
        )}
      </header>
      <div className="settings-card-body">{children}</div>
    </article>
  );
}

function SettingsToggle({
  checked,
  disabled,
  label,
  description,
  onChange
}: {
  checked: boolean;
  disabled: boolean;
  label: string;
  description: string;
  onChange(value: boolean): void;
}) {
  return (
    <div className="settings-setting-row">
      <div>
        <div className="settings-setting-title">{label}</div>
        <div className="settings-setting-description">
          {description}
        </div>
      </div>
      <SettingsSwitch
        checked={checked}
        disabled={disabled}
        label={label}
        onChange={onChange}
      />
    </div>
  );
}

function SettingsSwitch({
  checked,
  disabled,
  label,
  onChange
}: {
  checked: boolean;
  disabled: boolean;
  label: string;
  onChange(value: boolean): void;
}) {
  return (
    <button
      aria-label={label}
      aria-pressed={checked}
      className={`settings-switch${checked ? " active" : ""}`}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      type="button"
    >
      <span className="settings-switch-thumb" />
    </button>
  );
}

function SettingsOption({
  active,
  icon,
  title,
  description,
  onClick
}: {
  active: boolean;
  icon: IconName;
  title: string;
  description: string;
  onClick(): void;
}) {
  return (
    <button
      aria-pressed={active}
      className={`settings-option${active ? " active" : ""}`}
      onClick={onClick}
      type="button"
    >
      <span className="settings-option-head">
        <span className="settings-option-icon">
          <Icon name={icon} size={15} />
        </span>
        <span className="settings-option-title">{title}</span>
      </span>
      <span className="settings-option-description">
        {description}
      </span>
    </button>
  );
}

function Detail({
  label,
  value
}: {
  label: string;
  value: string;
}) {
  return (
    <div className="detail-row">
      <dt>{label}</dt>
      <dd title={value}>{value}</dd>
    </div>
  );
}

function formatAiSettingsError(
  error: GitReadErrorDto
): string {
  if (error.code === "AUTHENTICATION_FAILED") {
    return "认证失败，请检查 API Key。";
  }
  if (error.code === "COMMAND_TIMEOUT") {
    return "连接超时，请检查 API URL 和网络。";
  }
  return error.message;
}
