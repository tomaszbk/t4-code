import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import {
  ChevronLeftIcon,
  ChevronRightIcon,
  CircleAlertIcon,
  SearchIcon,
  XIcon,
} from "lucide-react";
import { useNavigate } from "@tanstack/react-router";
import { useAtomValue } from "@effect/atom-react";
import { T, useGT, useMessages, part, plural } from "gt-react";

import { mcpFailuresByEnvironmentAtom } from "../../state/presentation";
import { useEnvironments } from "../../state/environments";
import { cn } from "../../lib/utils";
import { AppRouteModalClose } from "../AppRouteModal";
import { Button } from "../ui/button";
import { SETTINGS_SECTION_ICONS } from "./SettingsSidebarNav";
import { useSettingsSectionPrefetch } from "./useSettingsSectionPrefetch";
import {
  searchSettings,
  settingsNavGroups,
  SETTINGS_NAV_LABELS,
  SETTINGS_SECTION_LABELS,
  type SettingsPath,
  type SettingsSearchItem,
} from "./settingsSearch";
import {
  useAvailableSettingsSearchItems,
  useHasSecretProvidersEnvironment,
} from "./useAvailableSettingsSearchItems";

function mobileGroupRank(paths: ReadonlyArray<SettingsPath>): number {
  if (paths.includes("/settings/connections")) return 0;
  if (paths.includes("/settings/general")) return 1;
  if (paths.includes("/settings/providers")) return 2;
  if (paths.includes("/settings/projects")) return 3;
  return 4;
}

export function MobileSettingsNav({ onSelectSection }: { onSelectSection: () => void }) {
  const gt = useGT();
  const m = useMessages();
  const navigate = useNavigate();
  const preloadSection = useSettingsSectionPrefetch();
  const { environments } = useEnvironments();
  const mcpIssues = useAtomValue(mcpFailuresByEnvironmentAtom);
  const searchableItems = useAvailableSettingsSearchItems();
  const navGroups = settingsNavGroups(useHasSecretProvidersEnvironment()).toSorted(
    (left, right) => mobileGroupRank(left.paths) - mobileGroupRank(right.paths),
  );

  const [searchOpen, setSearchOpen] = useState(false);
  const [query, setQuery] = useState("");
  const searchInputRef = useRef<HTMLInputElement>(null);
  const results = searchSettings(query, searchableItems, m);
  const isSearching = query.trim().length > 0;

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- focuses the mobile settings search input when opened
  useEffect(() => {
    if (searchOpen) searchInputRef.current?.focus();
  }, [searchOpen]);

  const closeSearch = () => {
    setQuery("");
    setSearchOpen(false);
  };

  const handleSectionClick = (to: SettingsPath) => {
    closeSearch();
    onSelectSection();
    void navigate({
      to,
      hash: "",
      replace: true,
      hashScrollIntoView: false,
    });
  };

  const handleSearchResultClick = (item: SettingsSearchItem) => {
    closeSearch();
    onSelectSection();
    const targetId = item.targetId ?? item.id;
    void navigate({
      to: item.to,
      hash: targetId,
      replace: true,
      hashScrollIntoView: false,
      state: { settingsTargetHighlight: true },
    });
  };

  const handleSearchKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      closeSearch();
      return;
    }
    if (event.key === "Enter" && results[0]) {
      event.preventDefault();
      handleSearchResultClick(results[0]);
    }
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col bg-foreground/[0.04] text-foreground">
      <header className="flex h-13 shrink-0 items-center gap-2 px-4">
        {searchOpen ? (
          <>
            <Button
              type="button"
              size="icon-sm"
              variant="ghost"
              className="-ms-2 shrink-0"
              data-settings-mobile-back=""
              aria-label={gt`Back`}
              onClick={closeSearch}
            >
              <ChevronLeftIcon className="size-5" />
            </Button>
            <div className="flex h-9 min-w-0 flex-1 items-center gap-2 rounded-xl bg-foreground/[0.06] px-3 dark:bg-foreground/[0.08]">
              <SearchIcon aria-hidden className="size-4 shrink-0 text-muted-foreground" />
              <input
                ref={searchInputRef}
                type="text"
                value={query}
                onChange={(event) => setQuery(event.currentTarget.value)}
                onKeyDown={handleSearchKeyDown}
                placeholder={gt`Search settings`}
                aria-label={gt`Search settings`}
                className="min-w-0 flex-1 bg-transparent text-base text-foreground outline-none placeholder:text-muted-foreground"
              />
              {isSearching ? (
                <button
                  type="button"
                  aria-label={gt`Clear settings search`}
                  onClick={() => {
                    setQuery("");
                    searchInputRef.current?.focus();
                  }}
                  className="-me-2 inline-flex size-9 shrink-0 items-center justify-center rounded-full text-muted-foreground active:bg-foreground/10"
                >
                  <XIcon className="size-3.5" />
                </button>
              ) : null}
            </div>
            <AppRouteModalClose />
          </>
        ) : (
          <>
            <h1 className="min-w-0 flex-1 truncate text-xl font-semibold tracking-tight text-foreground">
              {gt`Settings`}
            </h1>
            <div className="flex shrink-0 items-center gap-1">
              <Button
                type="button"
                size="icon-sm"
                variant="ghost"
                aria-label={gt`Search settings`}
                onClick={() => setSearchOpen(true)}
              >
                <SearchIcon className="size-5" />
              </Button>
              <AppRouteModalClose />
            </div>
          </>
        )}
      </header>

      <nav
        aria-label={gt`Settings sections`}
        className="flex-1 overflow-y-auto rounded-t-3xl bg-background px-4 pt-3 pb-6"
      >
        {isSearching ? (
          results.length === 0 ? (
            <p role="status" className="px-2 py-8 text-center text-sm text-muted-foreground">
              <T>No settings found</T>
            </p>
          ) : (
            <div className="rounded-2xl bg-foreground/[0.055] py-1 dark:bg-foreground/15">
              {results.map((item) => {
                const Icon = SETTINGS_SECTION_ICONS[item.to];
                return (
                  <button
                    key={item.id}
                    type="button"
                    onPointerEnter={() => preloadSection(item.to)}
                    onClick={() => handleSearchResultClick(item)}
                    className="flex min-h-12 w-full cursor-pointer items-center gap-3.5 rounded-xl px-3.5 py-2.5 text-left transition-colors active:bg-foreground/[0.08] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring"
                  >
                    <Icon className="size-5 shrink-0 text-foreground/85" />
                    <span className="flex min-w-0 flex-1 flex-col">
                      <span className="truncate text-mobile-body font-normal text-foreground">
                        {m(item.title)}
                      </span>
                      <span className="truncate text-xs text-muted-foreground">
                        {m(SETTINGS_SECTION_LABELS[item.to])}
                      </span>
                    </span>
                    <ChevronRightIcon
                      aria-hidden
                      className="size-4 shrink-0 text-muted-foreground/45"
                    />
                  </button>
                );
              })}
            </div>
          )
        ) : (
          <div className="flex flex-col gap-4">
            {mcpIssues.length > 0 ? (
              <div className="rounded-2xl bg-warning/10 py-1 ring-1 ring-inset ring-warning/25">
                {mcpIssues.map(({ environmentId, label, failures }) => {
                  const count = new Set(
                    failures.map(({ definedBy, projectId, name }) =>
                      JSON.stringify([definedBy, projectId, name]),
                    ),
                  ).size;
                  const message = gt`${plural(
                    { count },
                    {
                      one: part`${{ count }} MCP server needs attention`,
                      other: part`${{ count }} MCP servers need attention`,
                    },
                  )}`;
                  return (
                    <button
                      key={environmentId}
                      type="button"
                      onClick={() => {
                        onSelectSection();
                        void navigate({
                          to: "/settings/tools",
                          search: { machine: environmentId },
                          replace: true,
                        });
                      }}
                      className="flex min-h-12 w-full cursor-pointer items-center gap-3.5 rounded-xl px-3.5 py-2.5 text-left transition-colors active:bg-warning/15 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring"
                    >
                      <CircleAlertIcon aria-hidden className="size-5 shrink-0 text-warning" />
                      <span className="flex min-w-0 flex-1 flex-col">
                        <span className="text-sm font-medium text-foreground">{message}</span>
                        {mcpIssues.length > 1 ? (
                          <span className="truncate text-xs text-muted-foreground">{label}</span>
                        ) : null}
                      </span>
                      <ChevronRightIcon
                        aria-hidden
                        className="size-4 shrink-0 text-muted-foreground/45"
                      />
                    </button>
                  );
                })}
              </div>
            ) : null}

            {navGroups.map((group, index) => (
              <section key={group.heading} aria-labelledby={`mobile-settings-group-${index}`}>
                <h2
                  id={`mobile-settings-group-${index}`}
                  className={cn(
                    "px-3.5 pb-2 text-sm font-medium text-muted-foreground",
                    group.headingHidden && "sr-only",
                  )}
                >
                  {m(group.heading)}
                </h2>
                <div className="rounded-2xl bg-foreground/[0.055] py-1 dark:bg-foreground/15">
                  {group.paths.map((to) => {
                    const Icon = SETTINGS_SECTION_ICONS[to];
                    const trailingCount =
                      to === "/settings/connections" && environments.length > 0
                        ? environments.length
                        : null;
                    return (
                      <button
                        key={to}
                        type="button"
                        data-settings-section={to}
                        onPointerEnter={() => preloadSection(to)}
                        onClick={() => handleSectionClick(to)}
                        className="flex min-h-12 w-full cursor-pointer items-center gap-3.5 rounded-xl px-3.5 py-2.5 text-left transition-colors active:bg-foreground/[0.08] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring"
                      >
                        <Icon className="size-5 shrink-0 text-foreground/85" />
                        <span className="min-w-0 flex-1 truncate text-mobile-body font-normal text-foreground">
                          {m(SETTINGS_NAV_LABELS[to])}
                        </span>
                        {trailingCount !== null ? (
                          <span className="shrink-0 text-sm text-muted-foreground tabular-nums">
                            {trailingCount}
                          </span>
                        ) : null}
                        <ChevronRightIcon
                          aria-hidden
                          className="size-4 shrink-0 text-muted-foreground/45"
                        />
                      </button>
                    );
                  })}
                </div>
              </section>
            ))}
          </div>
        )}
      </nav>
    </div>
  );
}
