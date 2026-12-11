#!/usr/bin/env bash
set -e

# Usage: ./deploy.sh <VPS_IP> [SSH_PORT] [SSH_USER]
VPS_IP="$1"
SSH_PORT="${2:-22}"
SSH_USER="${3:-root}"

if [ -z "$VPS_IP" ]; then
    echo "Usage: $0 <VPS_IP> [SSH_PORT] [SSH_USER]"
    echo "Example: $0 103.123.45.67 22 root"
    exit 1
fi

echo "=========================================================="
echo "🚀 Deploying Indian Legal Engine to AIC Cloud ($VPS_IP:$SSH_PORT)"
echo "=========================================================="

if [ ! -f "release.tar.gz" ]; then
    if [ ! -f "indian-legal-engine-linux" ]; then
        echo "❌ Error: 'indian-legal-engine-linux' binary not found. Build it first."
        exit 1
    fi
    echo "📦 1. Preparing deployment bundle..."
    cp indian-legal-engine-linux indian-legal-engine
    tar -czf release.tar.gz indian-legal-engine data/statutes.db data/tantivy_index data/vector_index data/fastembed_cache data/ile_legal_glossary_normalized.json knowledge-base/ skills/
    rm -f indian-legal-engine
    echo "   ✓ Created fresh release.tar.gz"
else
    echo "📦 1. Using existing release bundle: release.tar.gz"
fi

BUNDLE_SIZE=$(du -h release.tar.gz | cut -f1)
echo "   ✓ Bundle size: $BUNDLE_SIZE"

echo "📤 2. Uploading bundle to VPS..."
scp -P "$SSH_PORT" release.tar.gz "$SSH_USER@$VPS_IP":/tmp/

echo "⚙️  3. Configuring and launching service on VPS..."
ssh -p "$SSH_PORT" "$SSH_USER@$VPS_IP" bash -s << 'EOF'
set -e

# Create app directory
mkdir -p /opt/indian-legal-engine
cd /opt/indian-legal-engine

# Stop existing service if running
systemctl stop legal-engine 2>/dev/null || true

# Unpack release
tar -xzf /tmp/release.tar.gz
chmod +x /opt/indian-legal-engine/indian-legal-engine
rm -f /tmp/release.tar.gz

# Install systemd service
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

# Reload and start service
systemctl daemon-reload
systemctl enable --now legal-engine

sleep 2

# Verify local API response
echo "🔍 Testing local health check on VPS..."
RESPONSE=$(curl -s "http://127.0.0.1:8080/api/v1/search?q=theft" | head -c 100)
echo "   ✓ API Response: $RESPONSE..."
echo "✅ Indian Legal Engine is LIVE and running on port 8080!"
EOF

echo "=========================================================="
echo "🎉 Deployment Complete!"
echo "   Test query from your machine:"
echo "   curl \"http://$VPS_IP:8080/api/v1/search?q=cheating\""
echo "=========================================================="
