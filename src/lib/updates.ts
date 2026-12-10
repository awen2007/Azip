export interface UpdateCheckResult {
  currentVersion: string;
  latestVersion: string;
  downloadUrl: string;
  notes: string;
  hasUpdate: boolean;
}

// 例如 "owner/AZip"。发布时只需在这里填入 GitHub 仓库。
export const GITHUB_REPOSITORY = "awen2007/Azip";
export const UPDATE_FEED_URL = GITHUB_REPOSITORY
  ? `https://api.github.com/repos/${GITHUB_REPOSITORY}/releases/latest`
  : "";

function parseVersion(version: string) {
  const match = /^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?$/.exec(version.trim());
  if (!match) throw new Error(`无法识别版本号：${version}`);
  return {
    numbers: match.slice(1, 4).map(Number),
    prerelease: match[4]?.split(".") || [],
  };
}

export function compareVersions(left: string, right: string) {
  const a = parseVersion(left);
  const b = parseVersion(right);
  for (let index = 0; index < 3; index += 1) {
    if (a.numbers[index] !== b.numbers[index]) return a.numbers[index] < b.numbers[index] ? -1 : 1;
  }
  if (!a.prerelease.length || !b.prerelease.length) {
    if (a.prerelease.length === b.prerelease.length) return 0;
    return a.prerelease.length ? -1 : 1;
  }
  for (let index = 0; index < Math.max(a.prerelease.length, b.prerelease.length); index += 1) {
    const leftPart = a.prerelease[index];
    const rightPart = b.prerelease[index];
    if (leftPart === undefined) return -1;
    if (rightPart === undefined) return 1;
    if (leftPart === rightPart) continue;
    const leftNumber = /^\d+$/.test(leftPart) ? Number(leftPart) : null;
    const rightNumber = /^\d+$/.test(rightPart) ? Number(rightPart) : null;
    if (leftNumber !== null && rightNumber !== null) return leftNumber < rightNumber ? -1 : 1;
    if (leftNumber !== null) return -1;
    if (rightNumber !== null) return 1;
    return leftPart < rightPart ? -1 : 1;
  }
  return 0;
}

interface GitHubRelease {
  tag_name?: unknown;
  html_url?: unknown;
  body?: unknown;
}

export function updateFromGitHubRelease(currentVersion: string, data: GitHubRelease): UpdateCheckResult {
  if (typeof data.tag_name !== "string" || typeof data.html_url !== "string") {
    throw new Error("GitHub Release 更新信息格式不正确");
  }
  const downloadUrl = new URL(data.html_url);
  if (downloadUrl.protocol !== "https:" || downloadUrl.hostname !== "github.com") {
    throw new Error("更新地址必须指向 GitHub Releases");
  }
  const latestVersion = data.tag_name.replace(/^v/, "");
  return {
    currentVersion,
    latestVersion,
    downloadUrl: downloadUrl.toString(),
    notes: typeof data.body === "string" ? data.body : "",
    hasUpdate: compareVersions(latestVersion, currentVersion) > 0,
  };
}

export async function checkForUpdates(currentVersion: string): Promise<UpdateCheckResult> {
  if (!UPDATE_FEED_URL) throw new Error("尚未配置 GitHub Releases 更新源");
  const response = await fetch(UPDATE_FEED_URL, {
    cache: "no-store",
    headers: { Accept: "application/vnd.github+json" },
  });
  if (response.status === 404) throw new Error("仓库尚未发布正式版本，或更新仓库不可访问");
  if (!response.ok) throw new Error(`检查更新失败（HTTP ${response.status}）`);
  const data = await response.json() as GitHubRelease;
  return updateFromGitHubRelease(currentVersion, data);
}
