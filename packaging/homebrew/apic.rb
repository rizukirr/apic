class Apic < Formula
  desc "Git-friendly CLI for designing and collaborating on API contracts"
  homepage "https://github.com/rizukirr/apic"
  version "1.2.1"
  license "GPL-3.0-only"

  on_macos do
    on_arm do
      url "https://github.com/rizukirr/apic/releases/download/v#{version}/apic-v#{version}-aarch64-apple-darwin.tar.gz"
      sha256 "447c32d981e5809909538769fd0046ff23d03bbfd7dc093671e2b6beed0302b4"
    end
    on_intel do
      url "https://github.com/rizukirr/apic/releases/download/v#{version}/apic-v#{version}-x86_64-apple-darwin.tar.gz"
      sha256 "b95fd061224fdb505d9d94bfd09130a050703798b7683c7aeb5d3344a0031ddc"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/rizukirr/apic/releases/download/v#{version}/apic-v#{version}-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "b35c6d7671d89b9b1e211c28c0f9006f2bdfffafa9aeb2839a63db7db25591ec"
    end
    on_intel do
      url "https://github.com/rizukirr/apic/releases/download/v#{version}/apic-v#{version}-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "497bcd2d1c037d8ea7226468b76fc30301505bd8962b7875bb1ee5de63dcdcc5"
    end
  end

  def install
    bin.install "apic"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/apic --version")
  end
end
