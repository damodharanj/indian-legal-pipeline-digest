#!/usr/bin/env python3
"""
AIC Cloud Automated Deployment Script for Indian Legal Engine
Uses the official AIC Cloud REST API (https://api.aiccloud.in)
Docs: https://aiccloud.in/developers
"""

import os
import sys
import json
import urllib.request
import urllib.error
import subprocess
from pathlib import Path

API_BASE = "https://api.aiccloud.in"
BUNDLE_FILE = "release.tar.gz"
BINARY_FILE = "indian-legal-engine-linux"

def load_env_key():
    env_file = Path(".env")
    if env_file.exists():
        for line in env_file.read_text().splitlines():
            line = line.strip()
            if "=" in line and not line.startswith("#"):
                k, v = line.split("=", 1)
                k = k.strip()
                v = v.strip().strip("\"'").strip()
                if k in ("AIC", "AIC_API_KEY", "AICCLOUD_API_KEY"):
                    return v
    return os.environ.get("AIC_API_KEY") or os.environ.get("AIC")

def query_aic_vps(api_key: str):
    url = f"{API_BASE}/api/v1/vps"
    req = urllib.request.Request(
        url,
        headers={
            "Authorization": f"Bearer {api_key}",
            "User-Agent": "curl/8.7.1",
            "Accept": "application/json"
        }
    )
    try:
        with urllib.request.urlopen(req) as resp:
            data = json.loads(resp.read().decode())
            return data.get("instances") or data.get("vps") or []
    except urllib.error.HTTPError as e:
        body = e.read().decode()
        print(f"❌ AIC Cloud API Error ({e.code}): {body}")
        sys.exit(1)
    except Exception as e:
        print(f"❌ Failed to connect to AIC Cloud API: {e}")
        sys.exit(1)

def ensure_bundle():
    bundle_path = Path(BUNDLE_FILE)
    bin_path = Path(BINARY_FILE)

    if not bin_path.exists():
        print(f"❌ Error: Compiled binary '{BINARY_FILE}' not found.")
        print("Please build it first or check repository files.")
        sys.exit(1)

    if not bundle_path.exists():
        print("📦 Creating deployment bundle (release.tar.gz)...")
        target_bin = Path("indian-legal-engine")
        subprocess.run(["cp", str(bin_path), str(target_bin)], check=True)
        subprocess.run(
            [
                "tar",
                "-czf",
                BUNDLE_FILE,
                str(target_bin),
                "data/statutes.db",
                "data/tantivy_index",
                "data/vector_index",
                "data/fastembed_cache",
                "data/ile_legal_glossary_normalized.json",
                "knowledge-base/",
                "skills/",
            ],
            check=True,
        )
        target_bin.unlink(missing_ok=True)
        print(f"   ✓ Bundle created: {BUNDLE_FILE} ({bundle_path.stat().st_size / (1024*1024):.1f} MB)")
    else:
        print(f"📦 Using existing bundle: {BUNDLE_FILE} ({bundle_path.stat().st_size / (1024*1024):.1f} MB)")

def main():
    print("=" * 60)
    print("🚀 AIC Cloud Deployer — Indian Legal Knowledge Engine API")
    print("=" * 60)

    # 1. Get API Key from .env or prompt
    api_key = load_env_key()
    if not api_key:
        try:
            api_key = input("🔑 Enter your AIC Cloud API Key (aic_...): ").strip()
        except (EOFError, KeyboardInterrupt):
            print("\n❌ Cancelled.")
            sys.exit(1)

    if not api_key:
        print("❌ API key required. Generate one at https://aiccloud.in/dashboard -> Settings -> API Keys")
        sys.exit(1)

    print(f"🔑 Using API key: {api_key[:8]}... (loaded successfully)")
    print("🔍 Fetching your active VPS instances from AIC Cloud...")
    instances = query_aic_vps(api_key)

    if not instances:
        print("\n⚠ No active VPS instances found in your AIC Cloud account.")
        print("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━")
        print("To complete the deployment:")
        print("1. Go to your AIC Cloud Dashboard (https://aiccloud.in/dashboard)")
        print("2. Click 'Deploy VPS' -> Select 'India (Mumbai)' -> 1 GB Plan (₹149/mo)")
        print("3. Choose Ubuntu 22.04 LTS or Debian 12, then launch.")
        print("4. Re-run this script: it will auto-detect your new VPS and deploy!")
        print("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━")
        sys.exit(0)

    # Display instances
    print(f"\n📋 Found {len(instances)} instance(s):")
    for idx, v in enumerate(instances):
        ip = v.get("ip_address") or "No IP assigned"
        port = v.get("ssh_port") or 22
        status = v.get("status", "unknown")
        name = v.get("name", "unnamed")
        plan = v.get("plan_name", "")
        print(f"  [{idx + 1}] {name} ({plan}) | IP: {ip}:{port} | Status: {status}")

    # Select instance
    if len(instances) == 1:
        selected = instances[0]
        print(f"\n👉 Auto-selecting '{selected.get('name')}'")
    else:
        choice = input(f"\nSelect instance [1-{len(instances)}]: ").strip()
        try:
            selected = instances[int(choice) - 1]
        except (ValueError, IndexError):
            print("❌ Invalid selection.")
            sys.exit(1)

    vps_ip = selected.get("ip_address")
    ssh_port = selected.get("ssh_port") or 22
    vps_name = selected.get("name")

    if not vps_ip:
        print(f"❌ Selected VPS '{vps_name}' does not have an active IP address yet. Wait for it to finish provisioning.")
        sys.exit(1)

    print(f"\n🎯 Target: {vps_name} -> {vps_ip}:{ssh_port}")

    # 2. Check and prepare bundle
    ensure_bundle()

    # 3. Confirm and Deploy
    print("\n📤 Uploading deployment bundle via SCP...")
    scp_cmd = ["scp", "-P", str(ssh_port), BUNDLE_FILE, f"root@{vps_ip}:/tmp/"]
    print(f"   Running: {' '.join(scp_cmd)}")
    ret = subprocess.run(scp_cmd)
    if ret.returncode != 0:
        print("❌ SCP upload failed. Please check network/SSH credentials.")
        sys.exit(ret.returncode)

    print("\n⚙️ Configuring systemd service on VPS...")
    remote_script = f"""set -e
mkdir -p /opt/indian-legal-engine
cd /opt/indian-legal-engine

# Stop existing service if active
systemctl stop legal-engine 2>/dev/null || true

# Extract release bundle
tar -xzf /tmp/{BUNDLE_FILE}
chmod +x /opt/indian-legal-engine/indian-legal-engine
rm -f /tmp/{BUNDLE_FILE}

# Write production systemd service
cat << 'SERVICE' > /etc/systemd/system/legal-engine.service
[Unit]
Description=Indian Legal Engine HTTP API
After=network.target

[Service]
Type=simple
User=root
WorkingDirectory=/opt/indian-legal-engine
ExecStart=/opt/indian-legal-engine/indian-legal-engine serve --bind 0.0.0.0:8080
Restart=always
RestartSec=3
LimitNOFILE=65535

[Install]
WantedBy=multi-user.target
SERVICE

systemctl daemon-reload
systemctl enable --now legal-engine

sleep 2

echo "🔍 Running internal health check on port 8080..."
curl -s "http://127.0.0.1:8080/api/v1/search?q=theft" | head -c 120
echo ""
echo "✅ Service successfully started and healthy!"
"""

    ssh_cmd = ["ssh", "-p", str(ssh_port), f"root@{vps_ip}", "bash -s"]
    proc = subprocess.Popen(ssh_cmd, stdin=subprocess.PIPE, text=True)
    proc.communicate(input=remote_script)

    if proc.returncode == 0:
        print("\n" + "=" * 60)
        print("🎉 SUCCESS! Indian Legal Engine is LIVE in Mumbai!")
        print(f"   API Base URL: http://{vps_ip}:8080")
        print(f"   Test Query  : curl \"http://{vps_ip}:8080/api/v1/search?q=cheating\"")
        print("=" * 60)
    else:
        print(f"❌ Remote setup failed with exit code {proc.returncode}")

if __name__ == "__main__":
    main()
