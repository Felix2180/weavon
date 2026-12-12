### Fixed

- The LaTeX reader reads text inside nested citations in time that grows with
  the text. Before, each token was copied once for each open citation, so a
  deep nest of unclosed citations before a long text could hang.
