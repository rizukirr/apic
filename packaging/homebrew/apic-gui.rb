cask "apic-gui" do
  arch arm: "aarch64", intel: "x86_64"

  version "1.3.0"
  sha256 arm:   "43b4b640c44c498baef934164c9392a421ba105398bbbe6bcccc0b3cd0545d8b",
         intel: "b22dc5cd2a4b4d3a2647c54b572968bd560901310c5a7aa48d68e5d00df9cf17"

  url "https://github.com/rizukirr/apic/releases/download/v#{version}/apic-gui-v#{version}-#{arch}-apple-darwin.app.zip"
  name "apic"
  desc "Desktop GUI for designing and collaborating on API contracts"
  homepage "https://github.com/rizukirr/apic"

  livecheck do
    url :url
    strategy :github_latest
  end

  app "apic.app"

  # The app is not signed or notarized, so clear the quarantine flag that
  # Gatekeeper would otherwise use to block the first launch.
  postflight do
    system_command "/usr/bin/xattr",
                   args: ["-dr", "com.apple.quarantine", "#{appdir}/apic.app"]
  end

  zap trash: [
    "~/Library/Application Support/apic-gui",
    "~/Library/Saved Application State/com.rizukirr.apic-gui.savedState",
  ]
end
