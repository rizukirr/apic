cask "apic-gui" do
  arch arm: "aarch64", intel: "x86_64"

  version "1.4.0"
  sha256 arm:   "4286d92d5190fcdf030085434ef16f1afdbc6a06b5ffc26f986fb1773213351a",
         intel: "ce98a0220fe7e2366e95b0f478008c74def5041364922976a493882cf4f88f71"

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
