import { useCallback, useMemo } from "react";
import type { SessionMeta } from "@/types";

interface UseSessionSearchOptions {
  sessions: SessionMeta[];
  providerFilter: string;
  providerIds?: readonly string[];
}

interface UseSessionSearchResult {
  search: (query: string) => SessionMeta[];
}

/**
 * 会话元数据（标题、摘要、项目目录等）的字面、不分大小写搜索；多个词须全部出现。
 * 结果顺序由页面决定。
 */
export function useSessionSearch({
  sessions,
  providerFilter,
  providerIds,
}: UseSessionSearchOptions): UseSessionSearchResult {
  // 每个会话列表最多准备一次，而且只在第一次非空搜索时才准备；
  // 切换应用筛选不会重建元数据，也不建子串倒排。
  const getRecords = useMemo(() => {
    let records: { session: SessionMeta; text: string }[] | undefined;
    return () =>
      (records ??= sessions.map((session) => ({
        session,
        text: [
          session.sessionId,
          session.title,
          session.summary,
          session.projectDir,
          session.sourcePath,
        ]
          .filter(Boolean)
          .join("\n")
          .toLowerCase(),
      })));
  }, [sessions]);

  const search = useCallback(
    (query: string): SessionMeta[] => {
      const allowed = (session: SessionMeta) =>
        (providerFilter === "all" || session.providerId === providerFilter) &&
        (!providerIds || providerIds.includes(session.providerId));
      const terms = query.toLowerCase().trim().split(/\s+/).filter(Boolean);
      if (terms.length === 0) return sessions.filter(allowed);
      return getRecords()
        .filter(
          ({ session, text }) =>
            allowed(session) && terms.every((term) => text.includes(term)),
        )
        .map(({ session }) => session);
    },
    [sessions, getRecords, providerFilter, providerIds],
  );

  return useMemo(() => ({ search }), [search]);
}
