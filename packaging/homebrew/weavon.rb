# The Homebrew formula for the weavon/homebrew-tap repository.
# packaging/update_manifests.py writes the version and the SHA-256 values of a release.
class Weavon < Formula
  desc "Convert documents between formats, compatible with Pandoc 3.14"
  homepage "https://weavon.org/"
  version "0.3.0"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/weavon/weavon/releases/download/v0.3.0/weavon-v0.3.0-aarch64-apple-darwin.tar.gz"
      sha256 "c484ef1e1f6cdc925955411c83c8a1a038f051533f6641ae3374f2fde2256e08"
    end
    on_intel do
      url "https://github.com/weavon/weavon/releases/download/v0.3.0/weavon-v0.3.0-x86_64-apple-darwin.tar.gz"
      sha256 "6a24e0b82acf67e80716e3fa879cbb3ebe17904cdfe21e3af431a477aa77c79a"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/weavon/weavon/releases/download/v0.3.0/weavon-v0.3.0-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "044bb58c7e7d47a7eb89519ab685d663a16179bf9249c5d687c67dffe672667f"
    end
    on_intel do
      url "https://github.com/weavon/weavon/releases/download/v0.3.0/weavon-v0.3.0-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "ffe74a7d08e9ecf68b7690189ff8c11e1626b6caf279608a3a511109e9991712"
    end
  end

  def install
    bin.install "weavon"
    generate_completions_from_executable(bin/"weavon", "completions")
    doc.install "README.md", "THIRD_PARTY_NOTICES.md", "THIRD_PARTY_LICENSES.html", "third_party"
  end

  def caveats
    <<~EOS
      Weavon runs in Pandoc 3.14 mode when you start it with the name pandoc.
      Turn on drop-in mode by running
        weavon setup --as-pandoc
      Remove the pandoc link later by running
        weavon setup --unlink
    EOS
  end

  test do
    assert_match "weavon #{version}", shell_output("#{bin}/weavon --version")
    (testpath/"hello.md").write "# Hello\n\nSome *text*.\n"
    system bin/"weavon", "hello.md", "-o", "hello.html"
    html = (testpath/"hello.html").read
    assert_match '<h1 id="hello">Hello</h1>', html
    assert_match "<em>text</em>", html
  end
end
