import React, { useState } from "react";
import handlerLogoMarkImg from "../assets/handler-logo-mark.png";

interface HandlerLogoProps {
  variant?: "mark" | "full";
  className?: string;
  size?: number;
}

/**
 * Official Handler Emblem (v0.9.16 Monochrome):
 * Transparent-background alpha mask extracted directly from the real Handler
 * brain-shield-H logo (outer black rounded-square border stripped).
 * Renders crisp pure white/off-white in dark mode and pure black/charcoal in light mode
 * via `var(--brand-logo-primary)` with zero visual disconnect from the app icon.
 */
export const HandlerLogo: React.FC<HandlerLogoProps> = ({
  variant = "mark",
  className = "",
  size = 20,
}) => {
  const mark = (
    <span
      role="img"
      aria-label="Handler"
      style={{
        width: size,
        height: size,
        backgroundColor: "var(--brand-logo-primary, #ecebe6)",
        WebkitMaskImage: `url(${handlerLogoMarkImg})`,
        maskImage: `url(${handlerLogoMarkImg})`,
        WebkitMaskRepeat: "no-repeat",
        maskRepeat: "no-repeat",
        WebkitMaskPosition: "center",
        maskPosition: "center",
        WebkitMaskSize: "contain",
        maskSize: "contain",
      }}
      className={`inline-block shrink-0 select-none ${variant === "mark" ? className : ""}`}
    />
  );

  if (variant === "mark") {
    return mark;
  }

  return (
    <div className={`inline-flex items-center gap-3 select-none ${className}`}>
      {mark}
      <div className="text-left leading-tight">
        <div
          className="text-base font-semibold tracking-[0.16em]"
          style={{ color: "var(--brand-logo-primary, #ecebe6)" }}
        >
          HANDLER
        </div>
        <div className="text-[10px] font-medium tracking-[0.14em] text-[var(--text-muted)] uppercase">
          AUTONOMOUS SECURITY AGENT
        </div>
      </div>
    </div>
  );
};

interface BrandIconProps {
  id: string;
  size?: number;
  className?: string;
}

/**
 * Fallback terminal box icon (`>_` in rounded dark-gray square) for agents/tools without a logo.
 */
export const TerminalFallbackIcon: React.FC<{ size?: number; className?: string }> = ({
  size = 24,
  className = "",
}) => (
  <span
    style={{ width: size, height: size }}
    className={`inline-flex items-center justify-center rounded-lg bg-[#2a2a2e] border border-white/10 text-[#d4d4d8] font-mono font-bold shrink-0 select-none ${className}`}
    aria-hidden="true"
  >
    <svg width={Math.round(size * 0.65)} height={Math.round(size * 0.65)} viewBox="0 0 20 20" fill="none">
      <path
        d="M4.5 6.5L8.5 10L4.5 13.5"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        d="M10.5 13.5H15.5"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
      />
    </svg>
  </span>
);

/**
 * Loads a bundled SVG/PNG or official network brand logo (with multi-URL fallback chain)
 * and degrades cleanly to `>_` only when completely offline.
 */
export const SmartBrandImg: React.FC<{
  src: string | string[];
  alt: string;
  size: number;
  className?: string;
}> = ({ src, alt, size, className = "" }) => {
  const sources = Array.isArray(src) ? src.filter(Boolean) : src ? [src] : [];
  const [idx, setIdx] = useState(0);
  const current = sources[idx] ?? "";

  if (!current) {
    return <TerminalFallbackIcon size={size} className={className} />;
  }

  return (
    <span
      style={{ width: size, height: size }}
      className={`inline-flex items-center justify-center rounded-lg bg-[#222226] border border-white/10 overflow-hidden shrink-0 select-none ${className}`}
    >
      <img
        src={current}
        alt={alt}
        width={Math.round(size * 0.78)}
        height={Math.round(size * 0.78)}
        style={{
          width: Math.round(size * 0.78),
          height: Math.round(size * 0.78),
        }}
        className="object-contain"
        loading="lazy"
        referrerPolicy="no-referrer"
        draggable={false}
        onError={() => setIdx((prev) => prev + 1)}
      />
    </span>
  );
};

const AGENT_ICON_MAP: Record<string, string> = {
  claude: "/icons/claudecode-color.svg",
  claude_code: "/icons/claudecode-color.svg",
  claude_desktop: "/icons/claude-color.svg",
  codex: "/icons/codex-color.svg",
  antigravity: "/icons/antigravity-color.svg",
  antigravity_cli: "/icons/antigravity-color.svg",
  agy: "/icons/antigravity-color.svg",
  opencode: "/icons/opencode.svg",
  cursor: "/icons/cursor.svg",
  vscode: "/icons/vscode.svg",
  code: "/icons/vscode.svg",
  jetbrains: "/icons/air.svg",
  jetbrains_air: "/icons/air.svg",
  air: "/icons/air.svg",
  openclaw: "/icons/openclaw.svg",
  grok: "/icons/grok.svg",
  gork: "/icons/grok.svg",
  gemini: "/icons/geminicli-color.svg",
  gemini_cli: "/icons/geminicli-color.svg",
  cyberstrike: "/icons/cyberstrike.png",
  pi: "/icons/pi.svg",
  hermes: "/icons/hermes.png",
  deepseek_harness: "/icons/deepseek-color.svg",
  deepseek: "/icons/deepseek-color.svg",
};

/**
 * Official brand logo icons for external CLI/IDE Agents (matching Magpie + `>_` fallback).
 */
export const AgentBrandIcon: React.FC<BrandIconProps> = ({
  id,
  size = 24,
  className = "",
}) => {
  const norm = id.trim().toLowerCase().replace(/[\s-]+/g, "_");
  if (norm === "handler") {
    return <HandlerLogo size={size} className={className} />;
  }

  const exact = AGENT_ICON_MAP[norm];
  if (exact) {
    return <SmartBrandImg src={exact} alt={id} size={size} className={className} />;
  }
  for (const [k, src] of Object.entries(AGENT_ICON_MAP)) {
    if (norm.includes(k)) {
      return <SmartBrandImg src={src} alt={id} size={size} className={className} />;
    }
  }
  return <TerminalFallbackIcon size={size} className={className} />;
};

const KALI_SVG = (slug: string) =>
  `https://www.kali.org/tools/${slug}/images/${slug}-logo.svg`;

const TOOL_ICON_MAP: Record<string, string | string[]> = {
  // ---- 1. 资产测绘 (ReconAsset) ----
  tscanplus: "/icons/mcp/tscanplus.png",
  tscanplus_win_amd64: "/icons/mcp/tscanplus.png",
  nmap: ["https://nmap.org/images/sitelogo-nmap.svg", KALI_SVG("nmap")],
  masscan: [KALI_SVG("masscan"), "https://github.com/robertdavidgraham.png?size=64"],
  naabu: ["https://avatars.githubusercontent.com/u/50994705?s=64", "/icons/mcp/projectdiscovery.png"],
  rustscan: ["https://github.com/RustScan.png?size=64", "https://cdn.simpleicons.org/rust/ffffff"],
  subfinder: ["https://avatars.githubusercontent.com/u/50994705?s=64", "/icons/mcp/projectdiscovery.png"],
  amass: [KALI_SVG("amass"), "https://github.com/owasp-amass.png?size=64"],
  dnsx: ["https://avatars.githubusercontent.com/u/50994705?s=64", "/icons/mcp/projectdiscovery.png"],
  theharvester: [KALI_SVG("theharvester"), "https://github.com/laramies.png?size=64"],
  whois: ["https://cdn.simpleicons.org/icann/38bdf8", "https://cdn.simpleicons.org/linux/ffffff"],
  dig: ["https://www.isc.org/favicon.ico", "https://cdn.simpleicons.org/cloudflare/F38020"],
  arp_scan: [KALI_SVG("arp-scan"), "https://github.com/royhills.png?size=64"],
  "arp-scan": [KALI_SVG("arp-scan"), "https://github.com/royhills.png?size=64"],
  netdiscover: [KALI_SVG("netdiscover"), "/icons/mcp/kali.svg"],
  // ---- 2. Web 枚举 (WebEnum) ----
  httpx: ["https://avatars.githubusercontent.com/u/50994705?s=64", "/icons/mcp/projectdiscovery.png"],
  katana: ["https://avatars.githubusercontent.com/u/50994705?s=64", "/icons/mcp/projectdiscovery.png"],
  ffuf: [KALI_SVG("ffuf"), "https://github.com/ffuf.png?size=64"],
  feroxbuster: [KALI_SVG("feroxbuster"), "https://github.com/epi052.png?size=64"],
  gobuster: [KALI_SVG("gobuster"), "https://github.com/OJ.png?size=64"],
  dirsearch: [KALI_SVG("dirsearch"), "https://github.com/maurosoria.png?size=64"],
  wfuzz: [KALI_SVG("wfuzz"), "https://github.com/xmendez.png?size=64"],
  whatweb: [KALI_SVG("whatweb"), "https://github.com/urbanadventurer.png?size=64"],
  wafw00f: [KALI_SVG("wafw00f"), "https://github.com/EnableSecurity.png?size=64"],
  wpscan: [KALI_SVG("wpscan"), "https://github.com/wpscanteam.png?size=64"],
  arjun: ["https://github.com/s0md3v.png?size=64", KALI_SVG("arjun")],
  gau: ["https://github.com/lc.png?size=64", "https://cdn.simpleicons.org/go/00ADD8"],
  // ---- 3. 漏洞扫描 (VulnScan) ----
  nuclei: ["https://avatars.githubusercontent.com/u/50994705?s=64", "/icons/mcp/projectdiscovery.png"],
  sqlmap: [KALI_SVG("sqlmap"), "https://github.com/sqlmapproject.png?size=64"],
  nikto: [KALI_SVG("nikto"), "https://github.com/sullo.png?size=64"],
  dalfox: ["https://github.com/hahwul.png?size=64", "https://cdn.simpleicons.org/go/00ADD8"],
  commix: [KALI_SVG("commix"), "https://github.com/commixproject.png?size=64"],
  searchsploit: [KALI_SVG("exploitdb"), "https://github.com/offensive-security.png?size=64"],
  msfconsole: [KALI_SVG("metasploit-framework"), "https://cdn.simpleicons.org/metasploit/2596CD"],
  metasploit: [KALI_SVG("metasploit-framework"), "https://cdn.simpleicons.org/metasploit/2596CD"],
  semgrep: ["https://cdn.simpleicons.org/semgrep/2ECDA7", "/icons/mcp/semgrep.png"],
  trivy: ["https://cdn.simpleicons.org/trivy/1904DA", "/icons/mcp/trivy.png"],
  gitleaks: ["https://github.com/gitleaks.png?size=64", "https://cdn.simpleicons.org/git/F05032"],
  // ---- 4. 密码认证 (AuthCrypto) ----
  hydra: [KALI_SVG("hydra"), "https://github.com/vanhauser-thc.png?size=64"],
  john: [KALI_SVG("john"), "https://github.com/openwall.png?size=64"],
  hashcat: [KALI_SVG("hashcat"), "https://github.com/hashcat.png?size=64"],
  medusa: [KALI_SVG("medusa"), "https://github.com/jmk-foofus.png?size=64"],
  jwt_tool: ["https://github.com/ticarpi.png?size=64", "https://cdn.simpleicons.org/jsonwebtokens/ffffff"],
  hashid: [KALI_SVG("hashid"), "https://github.com/psypanda.png?size=64"],
  cewl: [KALI_SVG("cewl"), "https://github.com/digininja.png?size=64"],
  openssl: ["https://cdn.simpleicons.org/openssl/721412", "https://github.com/openssl.png?size=64"],
  // ---- 5. 二进制与 Pwn / RE (PwnBinary) ----
  gdb: ["https://www.gnu.org/graphics/heckert_gnu.transp.small.png", KALI_SVG("gdb")],
  gdb_multiarch: ["https://www.gnu.org/graphics/heckert_gnu.transp.small.png", KALI_SVG("gdb")],
  "gdb-multiarch": ["https://www.gnu.org/graphics/heckert_gnu.transp.small.png", KALI_SVG("gdb")],
  pwndbg: ["https://github.com/pwndbg.png?size=64", "https://www.gnu.org/graphics/heckert_gnu.transp.small.png"],
  radare2: [KALI_SVG("radare2"), "https://github.com/radareorg.png?size=64"],
  r2: [KALI_SVG("radare2"), "https://github.com/radareorg.png?size=64"],
  ghidra: [KALI_SVG("ghidra"), "https://github.com/NationalSecurityAgency.png?size=64"],
  checksec: ["https://github.com/slimm609.png?size=64", KALI_SVG("checksec")],
  ropgadget: ["https://github.com/JonathanSalwan.png?size=64", "/icons/mcp/kali.svg"],
  ropper: ["https://github.com/sashs.png?size=64", "/icons/mcp/kali.svg"],
  one_gadget: ["https://github.com/david942j.png?size=64", "https://cdn.simpleicons.org/ruby/CC342D"],
  patchelf: ["https://github.com/NixOS.png?size=64", "https://cdn.simpleicons.org/nixos/5277C3"],
  pwninit: ["https://github.com/io12.png?size=64", "https://cdn.simpleicons.org/rust/ffffff"],
  "seccomp-tools": ["https://github.com/david942j.png?size=64", "https://cdn.simpleicons.org/linux/FCC624"],
  upx: ["https://github.com/upx.png?size=64", "https://cdn.simpleicons.org/gnubash/4EAA25"],
  binwalk: [KALI_SVG("binwalk"), "https://github.com/ReFirmLabs.png?size=64"],
  wasm2wat: ["https://cdn.simpleicons.org/webassembly/654FF0", "https://github.com/WebAssembly.png?size=64"],
  apktool: [KALI_SVG("apktool"), "https://github.com/iBotPeaches.png?size=64"],
  jadx: ["https://github.com/skylot.png?size=64", "/icons/mcp/jadx.png"],
  pycdc: ["https://github.com/zrax.png?size=64", "https://cdn.simpleicons.org/python/3776AB"],
  frida: ["https://github.com/frida.png?size=64", "https://frida.re/favicon.ico"],
  "qemu-x86_64": ["https://cdn.simpleicons.org/qemu/FF6600", "https://github.com/qemu.png?size=64"],
  "qemu-system-x86_64": ["https://cdn.simpleicons.org/qemu/FF6600", "https://github.com/qemu.png?size=64"],
  qemu: ["https://cdn.simpleicons.org/qemu/FF6600", "https://github.com/qemu.png?size=64"],
  objdump: ["https://www.gnu.org/graphics/heckert_gnu.transp.small.png", "https://cdn.simpleicons.org/gnu/A42E2B"],
  readelf: ["https://www.gnu.org/graphics/heckert_gnu.transp.small.png", "https://cdn.simpleicons.org/gnu/A42E2B"],
  strace: ["https://github.com/strace.png?size=64", "https://cdn.simpleicons.org/linux/FCC624"],
  ltrace: ["https://cdn.simpleicons.org/linux/FCC624", "https://www.gnu.org/graphics/heckert_gnu.transp.small.png"],
  exiftool: ["https://exiftool.org/favicon.ico", "https://github.com/exiftool.png?size=64"],
  steghide: [KALI_SVG("steghide"), "/icons/mcp/kali.svg"],
  // ---- 6. 内网横向 (LateralAd) ----
  impacket: [KALI_SVG("impacket"), "https://github.com/fortra.png?size=64"],
  "impacket-secretsdump": [KALI_SVG("impacket"), "https://github.com/fortra.png?size=64"],
  nxc: [KALI_SVG("netexec"), "https://github.com/Pennyw0rth.png?size=64"],
  netexec: [KALI_SVG("netexec"), "https://github.com/Pennyw0rth.png?size=64"],
  evil_winrm: [KALI_SVG("evil-winrm"), "https://github.com/Hackplayers.png?size=64"],
  "evil-winrm": [KALI_SVG("evil-winrm"), "https://github.com/Hackplayers.png?size=64"],
  responder: [KALI_SVG("responder"), "https://github.com/lgandx.png?size=64"],
  bloodhound_py: [KALI_SVG("bloodhound"), "https://github.com/BloodHoundAD.png?size=64"],
  "bloodhound-python": [KALI_SVG("bloodhound"), "https://github.com/BloodHoundAD.png?size=64"],
  bloodhound: [KALI_SVG("bloodhound"), "https://github.com/BloodHoundAD.png?size=64"],
  smbclient: ["https://www.samba.org/samba/style/2010/grey/favicon.ico", "https://github.com/samba-team.png?size=64"],
  enum4linux: [KALI_SVG("enum4linux-ng"), "https://github.com/cddmp.png?size=64"],
  "enum4linux-ng": [KALI_SVG("enum4linux-ng"), "https://github.com/cddmp.png?size=64"],
  chisel: [KALI_SVG("chisel"), "https://github.com/jpillora.png?size=64"],
  proxychains4: [KALI_SVG("proxychains-ng"), "https://github.com/rofl0r.png?size=64"],
  proxychains: [KALI_SVG("proxychains-ng"), "https://github.com/rofl0r.png?size=64"],
  socat: [KALI_SVG("socat"), "https://cdn.simpleicons.org/linux/FCC624"],
  // ---- 7. 流量辅助与运行时 (TrafficAux) ----
  curl: ["https://cdn.simpleicons.org/curl/073551", "/icons/curl.svg"],
  mitmproxy: [KALI_SVG("mitmproxy"), "https://github.com/mitmproxy.png?size=64"],
  mitmdump: [KALI_SVG("mitmproxy"), "https://github.com/mitmproxy.png?size=64"],
  tshark: ["https://cdn.simpleicons.org/wireshark/1679A7", "https://www.wireshark.org/assets/images/wireshark-logo.png"],
  wireshark: ["https://cdn.simpleicons.org/wireshark/1679A7", "https://www.wireshark.org/assets/images/wireshark-logo.png"],
  tcpdump: [KALI_SVG("tcpdump"), "https://github.com/the-tcpdump-group.png?size=64"],
  burpsuite: ["https://cdn.simpleicons.org/burpsuite/FF6633", "/icons/mcp/burp.png"],
  yakit: ["/icons/mcp/yakit.png", "https://github.com/yaklang.png?size=64"],
  jq: ["https://cdn.simpleicons.org/jq/ffffff", "https://github.com/jqlang.png?size=64"],
  python3: ["https://cdn.simpleicons.org/python/3776AB", "https://github.com/python.png?size=64"],
  docker: ["https://cdn.simpleicons.org/docker/2496ED", "/icons/mcp/docker.svg"],
  github: "/icons/github.svg",
  // ---- Common Dynamic Kali Tools ----
  aircrack: [KALI_SVG("aircrack-ng"), "https://github.com/aircrack-ng.png?size=64"],
  bettercap: [KALI_SVG("bettercap"), "https://github.com/bettercap.png?size=64"],
  ettercap: [KALI_SVG("ettercap"), "https://github.com/Ettercap.png?size=64"],
  maltego: [KALI_SVG("maltego"), "https://github.com/paterva.png?size=64"],
  zaproxy: [KALI_SVG("zaproxy"), "https://cdn.simpleicons.org/owasp/ffffff"],
  wifite: [KALI_SVG("wifite"), "https://github.com/derv82.png?size=64"],
  kismet: [KALI_SVG("kismet"), "https://github.com/kismetwireless.png?size=64"],
  yara: [KALI_SVG("yara"), "https://github.com/VirusTotal.png?size=64"],
  autopsy: [KALI_SVG("autopsy"), "https://github.com/sleuthkit.png?size=64"],
  volatility: [KALI_SVG("volatility3"), "https://github.com/volatilityfoundation.png?size=64"],
  beef: [KALI_SVG("beef-xss"), "https://github.com/beefproject.png?size=64"],
  sherlock: [KALI_SVG("sherlock"), "https://github.com/sherlock-project.png?size=64"],
  spiderfoot: [KALI_SVG("spiderfoot"), "https://github.com/smicallef.png?size=64"],
  recon_ng: [KALI_SVG("recon-ng"), "https://github.com/lanmaster53.png?size=64"],
  dirb: [KALI_SVG("dirb"), "/icons/mcp/kali.svg"],
  dirbuster: [KALI_SVG("dirbuster"), "/icons/mcp/kali.svg"],
  ncat: [KALI_SVG("nmap"), "https://nmap.org/images/sitelogo-nmap.svg"],
  netcat: [KALI_SVG("netcat"), "/icons/mcp/kali.svg"],
  crackmapexec: [KALI_SVG("netexec"), "https://github.com/Pennyw0rth.png?size=64"],
  sliver: ["https://github.com/BishopFox.png?size=64", "/icons/mcp/kali.svg"],
  pwntools: ["https://github.com/Gallopsled.png?size=64", "https://cdn.simpleicons.org/python/3776AB"],
  angr: ["https://github.com/angr.png?size=64", "https://cdn.simpleicons.org/python/3776AB"],
  cutter: ["https://github.com/rizinorg.png?size=64", KALI_SVG("radare2")],
  rizin: ["https://github.com/rizinorg.png?size=64", KALI_SVG("radare2")],
  caido: ["/icons/mcp/caido.png", "https://github.com/caido.png?size=64"],
  kubectl: ["https://cdn.simpleicons.org/kubernetes/326CE5", "/icons/mcp/kubernetes.svg"],
  git: ["https://cdn.simpleicons.org/git/F05032", "/icons/github.svg"],
  tor: ["https://cdn.simpleicons.org/torproject/7D4698", KALI_SVG("tor")],
  openvpn: ["https://cdn.simpleicons.org/openvpn/EA7E20", "/icons/mcp/kali.svg"],
  wireguard: ["https://cdn.simpleicons.org/wireguard/88171A", "/icons/mcp/kali.svg"],
};

/**
 * Security tool icon loader using authentic official online logos (with multi-URL fallback chain)
 * plus automatic Kali Linux official tool SVG resolution for all dynamically discovered Kali tools.
 */
export const ToolBrandIcon: React.FC<
  BrandIconProps & { binary?: string }
> = ({ id, binary, size = 28, className = "" }) => {
  const idNorm = id.trim().toLowerCase();
  const binNorm = (binary?.trim().toLowerCase() ?? "").replace(/\.exe$/i, "");

  if (idNorm.startsWith("handler") || binNorm.startsWith("handler")) {
    return <HandlerLogo size={size} className={className} />;
  }

  const candidates = [idNorm, binNorm, idNorm.replace(/^kali_/, "")];
  for (const key of candidates) {
    if (!key) continue;
    if (TOOL_ICON_MAP[key]) {
      return (
        <SmartBrandImg
          src={TOOL_ICON_MAP[key]}
          alt={id}
          size={size}
          className={className}
        />
      );
    }
    for (const [k, src] of Object.entries(TOOL_ICON_MAP)) {
      if (k.length >= 3 && key.includes(k)) {
        return <SmartBrandImg src={src} alt={id} size={size} className={className} />;
      }
    }
  }

  // Dynamically discovered Kali tools & unknown binaries -> try Kali official tool SVG first, then Kali badge
  const kaliSlug = (binNorm || idNorm.replace(/^kali_/, "")).replace(/[^a-z0-9-]/g, "");
  if (kaliSlug) {
    return (
      <SmartBrandImg
        src={[KALI_SVG(kaliSlug), "/icons/mcp/kali.svg"]}
        alt={id}
        size={size}
        className={className}
      />
    );
  }
  return <SmartBrandImg src="/icons/mcp/kali.svg" alt={id} size={size} className={className} />;
};

/**
 * Provider brand badge using real Magpie SVG/PNG icons with `>_` fallback.
 */
export const ProviderBrandIcon: React.FC<BrandIconProps> = ({
  id,
  size = 16,
  className = "",
}) => {
  const norm = id.trim().toLowerCase();

  if (norm.includes("handler")) {
    return <HandlerLogo size={size} className={className} />;
  }
  if (norm.includes("magpie")) {
    return <SmartBrandImg src="/icons/magpie.svg" alt="Magpie" size={size} className={className} />;
  }
  if (norm.includes("typesafe") || norm.includes("jev")) {
    return <SmartBrandImg src="/icons/typesafe.png" alt="TypeSafe JEV" size={size} className={className} />;
  }
  if (norm.includes("deepseek")) {
    return <SmartBrandImg src="/icons/deepseek-color.svg" alt="DeepSeek" size={size} className={className} />;
  }
  if (norm.includes("glm") || norm.includes("zhipu")) {
    return <SmartBrandImg src="/icons/zhipu-color.svg" alt="Zhipu GLM" size={size} className={className} />;
  }
  if (norm.includes("qwen")) {
    return <SmartBrandImg src="/icons/qwen-color.svg" alt="Qwen" size={size} className={className} />;
  }
  if (norm.includes("ollama")) {
    return <SmartBrandImg src="/icons/ollama.svg" alt="Ollama" size={size} className={className} />;
  }
  if (norm.includes("strata") || norm.includes("local") || norm.includes("llama")) {
    return <SmartBrandImg src="/icons/llamacpp.svg" alt="Local Strata" size={size} className={className} />;
  }
  if (norm.includes("anthropic") || norm.includes("claude")) {
    return <SmartBrandImg src="/icons/anthropic.svg" alt="Anthropic" size={size} className={className} />;
  }
  if (norm.includes("openai") || norm.includes("gpt") || norm.includes("codex")) {
    return <SmartBrandImg src="/icons/openai.svg" alt="OpenAI" size={size} className={className} />;
  }
  if (norm.includes("google") || norm.includes("gemini")) {
    return <SmartBrandImg src="/icons/google-color.svg" alt="Google" size={size} className={className} />;
  }
  if (norm.includes("minimax")) {
    return <SmartBrandImg src="/icons/minimax-color.svg" alt="MiniMax" size={size} className={className} />;
  }
  if (norm.includes("grok") || norm.includes("xai")) {
    return <SmartBrandImg src="/icons/xai.svg" alt="xAI" size={size} className={className} />;
  }

  return <TerminalFallbackIcon size={size} className={className} />;
};

export interface PresetSubagentMeta {
  id: string;
  label: string;
  shortRole: string;
  description: string;
  accent: string;
  variant:
    | "diamond"
    | "lattice"
    | "prism"
    | "hex"
    | "spark"
    | "shield"
    | "neural_shield";
}

export const PRESET_SUBAGENTS: PresetSubagentMeta[] = [
  {
    id: "recon_scout",
    label: "Recon Scout · 侦察侦探",
    shortRole: "Recon Scout",
    description: "优先调用 Kali MCP 与只读探测，梳理攻击面、接口与指纹",
    accent: "#38bdf8",
    variant: "diamond",
  },
  {
    id: "web_auditor",
    label: "Web Auditor · Web 漏洞专家",
    shortRole: "Web Auditor",
    description: "专注 SQLi / SSRF / 认证绕过 / 文件读取 / RCE 与 HTTP 差分",
    accent: "#a855f7",
    variant: "lattice",
  },
  {
    id: "crypto_decoder",
    label: "Crypto Decoder · 密码解码专家",
    shortRole: "Crypto Decoder",
    description: "优先调用 CyberChef MCP 与脚本，处理多层编码、JWT、签名与密码学",
    accent: "#f59e0b",
    variant: "prism",
  },
  {
    id: "pwn_reverse",
    label: "Pwn & Reverse · 二进制逆向专家",
    shortRole: "Pwn & Reverse",
    description: "专注 ELF / WASM / APK 逆向分析、ROP 与 pwntools 漏洞利用",
    accent: "#f43f5e",
    variant: "hex",
  },
  {
    id: "exploit_builder",
    label: "Exploit Builder · 脚本利用工程师",
    shortRole: "Exploit Builder",
    description: "编写、运行并验证端到端 PoC / Exploit 与 Flag 取证脚本",
    accent: "#10b981",
    variant: "spark",
  },
  {
    id: "forensics_observer",
    label: "Observer · 只读审计复核员",
    shortRole: "Observer",
    description: "零修改复核证据路径、HardGate 结论与产物完整性",
    accent: "#818cf8",
    variant: "shield",
  },
  {
    id: "ai_security_auditor",
    label: "AI Security · AI 安全专家",
    shortRole: "AI Security",
    description:
      "参考朱雀 A.I.G 方法论：AI 基础设施指纹与 CVE 评估、Skill/MCP 意图一致性审计、提示词与 RAG 注入防护评估",
    accent: "#06b6d4",
    variant: "neural_shield",
  },
];

/**
 * Crisp geometric emblem for preset specialist subagents (Figure 3 & 4 style)
 * or official CLI brand icon for external CLI agents (claude / codex / gemini / opencode).
 */
export const SubagentGlyphIcon: React.FC<{
  kind: string;
  size?: number;
  className?: string;
}> = ({ kind, size = 20, className = "" }) => {
  const norm = kind.trim().toLowerCase().replace(/[\s-]+/g, "_");

  // External CLI agents get their real brand logo
  if (
    norm.includes("claude") ||
    norm.includes("codex") ||
    norm.includes("gemini") ||
    norm.includes("opencode") ||
    norm.includes("cyberstrike") ||
    norm.includes("openclaw") ||
    norm.includes("grok") ||
    norm.includes("gork") ||
    norm.includes("hermes") ||
    norm.includes("deepseek") ||
    norm === "pi" ||
    norm.startsWith("pi_") ||
    norm.includes("antigravity")
  ) {
    const brandId = norm.includes("claude")
      ? "claude"
      : norm.includes("codex")
        ? "codex"
        : norm.includes("gemini")
          ? "gemini"
          : norm.includes("opencode")
            ? "opencode"
            : norm.includes("cyberstrike")
              ? "cyberstrike"
              : norm.includes("grok") || norm.includes("gork")
                ? "grok"
                : norm.includes("openclaw")
                  ? "openclaw"
                  : norm.includes("hermes")
                    ? "hermes"
                    : norm.includes("deepseek")
                      ? "deepseek_harness"
                      : norm === "pi" || norm.startsWith("pi_")
                        ? "pi"
                        : "antigravity";
    return <AgentBrandIcon id={brandId} size={size} className={className} />;
  }

  // Deterministic specialist / role mapping
  let variant: PresetSubagentMeta["variant"] = "diamond";
  let c1 = "#a855f7";
  let c2 = "#6366f1";
  if (norm.includes("ai_security") || norm.includes("aig") || norm.includes("llm_audit")) {
    variant = "neural_shield";
    c1 = "#22d3ee";
    c2 = "#0284c7";
  } else if (norm.includes("recon") || norm.includes("scout")) {
    variant = "diamond";
    c1 = "#38bdf8";
    c2 = "#6366f1";
  } else if (norm.includes("web") || norm.includes("audit") || norm.includes("soldier")) {
    variant = "lattice";
    c1 = "#c084fc";
    c2 = "#7c3aed";
  } else if (norm.includes("crypto") || norm.includes("decod") || norm.includes("chef")) {
    variant = "prism";
    c1 = "#fbbf24";
    c2 = "#f97316";
  } else if (norm.includes("pwn") || norm.includes("rev")) {
    variant = "hex";
    c1 = "#fb7185";
    c2 = "#e11d48";
  } else if (norm.includes("exploit") || norm.includes("build") || norm.includes("general")) {
    variant = "spark";
    c1 = "#34d399";
    c2 = "#0ea5e9";
  } else if (norm.includes("observer") || norm.includes("forensic") || norm.includes("review")) {
    variant = "shield";
    c1 = "#818cf8";
    c2 = "#4f46e5";
  }

  return (
    <span
      style={{ width: size, height: size }}
      className={`inline-flex items-center justify-center shrink-0 select-none ${className}`}
      aria-hidden="true"
    >
      <svg width={size} height={size} viewBox="0 0 24 24" fill="none">
        {variant === "diamond" && (
          <>
            <polygon points="12,3 15.5,7.5 12,11 8.5,7.5" fill={c1} opacity="0.95" />
            <polygon points="12,13 15.5,16.5 12,21 8.5,16.5" fill={c2} opacity="0.95" />
            <polygon points="3,12 7.5,8.5 11,12 7.5,15.5" fill={c2} opacity="0.85" />
            <polygon points="13,12 16.5,8.5 21,12 16.5,15.5" fill={c1} opacity="0.85" />
            <circle cx="12" cy="12" r="1.6" fill="#f8fafc" />
          </>
        )}
        {variant === "lattice" && (
          <>
            <circle cx="12" cy="4.5" r="2.1" fill={c1} />
            <circle cx="7.5" cy="9" r="2.1" fill={c2} />
            <circle cx="16.5" cy="9" r="2.1" fill={c1} />
            <circle cx="4.5" cy="12" r="1.9" fill={c2} opacity="0.85" />
            <circle cx="12" cy="12" r="2.3" fill="#e9d5ff" />
            <circle cx="19.5" cy="12" r="1.9" fill={c1} opacity="0.85" />
            <circle cx="7.5" cy="15" r="2.1" fill={c1} />
            <circle cx="16.5" cy="15" r="2.1" fill={c2} />
            <circle cx="12" cy="19.5" r="2.1" fill={c2} />
          </>
        )}
        {variant === "prism" && (
          <>
            <polygon points="12,2.5 21,12 12,21.5 3,12" fill={c2} opacity="0.3" stroke={c1} strokeWidth="1.6" />
            <polygon points="12,6.5 17.5,12 12,17.5 6.5,12" fill={c1} opacity="0.9" />
            <circle cx="12" cy="12" r="2" fill="#18181b" />
          </>
        )}
        {variant === "hex" && (
          <>
            <polygon points="12,2.5 20,7 20,17 12,21.5 4,17 4,7" fill={c2} opacity="0.28" stroke={c1} strokeWidth="1.6" />
            <polygon points="12,7 16.5,9.5 16.5,14.5 12,17 7.5,14.5 7.5,9.5" fill={c1} opacity="0.92" />
          </>
        )}
        {variant === "spark" && (
          <>
            <path d="M12 2.5L14.8 9.2L21.5 12L14.8 14.8L12 21.5L9.2 14.8L2.5 12L9.2 9.2L12 2.5Z" fill={c1} opacity="0.95" />
            <circle cx="12" cy="12" r="2.2" fill={c2} />
          </>
        )}
        {variant === "shield" && (
          <>
            <path d="M12 3L19.5 6.2V12.2C19.5 16.6 16.2 19.9 12 21.3C7.8 19.9 4.5 16.6 4.5 12.2V6.2L12 3Z" fill={c2} opacity="0.35" stroke={c1} strokeWidth="1.6" />
            <polygon points="12,7.5 15.5,11.5 12,15.5 8.5,11.5" fill={c1} />
          </>
        )}
        {variant === "neural_shield" && (
          <>
            <path d="M12 2.5L20 5.8V12.1C20 16.9 16.5 20.3 12 21.6C7.5 20.3 4 16.9 4 12.1V5.8L12 2.5Z" fill={c2} opacity="0.28" stroke={c1} strokeWidth="1.6" />
            <line x1="8.5" y1="9.5" x2="12" y2="12" stroke={c1} strokeWidth="1.2" />
            <line x1="15.5" y1="9.5" x2="12" y2="12" stroke={c1} strokeWidth="1.2" />
            <line x1="12" y1="12" x2="12" y2="16.2" stroke={c1} strokeWidth="1.2" />
            <circle cx="8.5" cy="9.5" r="1.5" fill={c1} />
            <circle cx="15.5" cy="9.5" r="1.5" fill={c1} />
            <circle cx="12" cy="12" r="1.8" fill="#e0f2fe" />
            <circle cx="12" cy="16.2" r="1.5" fill={c1} />
          </>
        )}
      </svg>
    </span>
  );
};

const MCP_ICON_RULES: Array<[string[], string]> = [
  [["tscanplus", "tscan", "wuying", "无影"], "/icons/mcp/tscanplus.png"],
  [["burp", "portswigger"], "/icons/mcp/burp.png"],
  [["caido"], "/icons/mcp/caido.png"],
  [["pd-recon", "projectdiscovery", "subfinder", "httpx", "katana", "nuclei"], "/icons/mcp/projectdiscovery.png"],
  [["cyberspace", "fofa", "quake", "hunter"], "/icons/mcp/cyberspace.png"],
  [["hexstrike"], "/icons/mcp/hexstrike.png"],
  [["docker"], "/icons/mcp/docker.svg"],
  [["kali"], "/icons/mcp/kali.svg"],
  [["cyberchef"], "/icons/mcp/cyberchef.png"],
  [["cve", "nvd"], "/icons/mcp/cve.png"],
  [["kb", "知识"], "/icons/mcp/kb.svg"],
  [["ida", "re-mcp", "hexrays"], "/icons/mcp/ida.png"],
  [["rea"], "/icons/mcp/rea.png"],
  [["yakit", "yaklang"], "/icons/mcp/yakit.png"],
  [["semgrep"], "/icons/mcp/semgrep.png"],
  [["trivy", "aqua"], "/icons/mcp/trivy.png"],
  [["aig", "zhuque", "tencent"], "/icons/mcp/aig.png"],
  [["jadx", "apk"], "/icons/mcp/jadx.png"],
  [["cloud", "k8s", "kubernetes", "aws"], "/icons/mcp/kubernetes.svg"],
  [["osint", "shodan"], "/icons/mcp/osint.png"],
  [["fetch", "web-recon"], "/icons/mcp/fetch.svg"],
  [["codex", "redteam"], "/icons/codex-color.svg"],
  [["github"], "/icons/github.svg"],
  [["memory-mcp", "memory_mcp", "memory"], "/icons/mcp/handler-memory.png"],
  [["sequential", "thinking", "filesystem"], "/icons/mcp/memory.svg"],
];

/**
 * Authentic downloaded official brand logos for every Handler Built-in, Discover, and external MCP server.
 */
export const McpBrandIcon: React.FC<{ id: string; name?: string; size?: number; className?: string }> = ({
  id,
  name = "",
  size = 24,
  className = "",
}) => {
  const key = `${id} ${name}`.toLowerCase();
  for (const [patterns, src] of MCP_ICON_RULES) {
    if (patterns.some((p) => key.includes(p))) {
      return <SmartBrandImg src={src} alt={name || id} size={size} className={className} />;
    }
  }
  return <SmartBrandImg src="/icons/mcp/memory.svg" alt={name || id} size={size} className={className} />;
};
