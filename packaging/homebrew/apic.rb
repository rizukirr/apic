class Apic < Formula
  desc "Git-friendly CLI for designing and collaborating on API contracts"
  homepage "https://github.com/rizukirr/apic"
  version "1.3.0"
  license "GPL-3.0-only"

  on_macos do
    on_arm do
      url "https://github.com/rizukirr/apic/releases/download/v#{version}/apic-v#{version}-aarch64-apple-darwin.tar.gz"
      sha256 "6ffaed501cfde884dfe437b3a9dac8db09a003473340816bb76d5fa7a453eba5"
    end
    on_intel do
      url "https://github.com/rizukirr/apic/releases/download/v#{version}/apic-v#{version}-x86_64-apple-darwin.tar.gz"
      sha256 "36094ebc07ac9154f749b927d7583661e1a45047315f21248cb5315c60229b94"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/rizukirr/apic/releases/download/v#{version}/apic-v#{version}-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "ce27f90c5b0d4c2e8bbd1498ff58f59e51f02e3a1f6b75ead8cb5fdfd8e0d129"
    end
    on_intel do
      url "https://github.com/rizukirr/apic/releases/download/v#{version}/apic-v#{version}-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "1ba3b95a9a7dbdcfbde9cf2786108bf714c39614e5f2a92cb47ae100ba8d3175"
    end
  end

  def install
    bin.install "apic"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/apic --version")
  end
end
