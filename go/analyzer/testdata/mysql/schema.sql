CREATE TABLE users (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    email VARCHAR(255) NOT NULL,
    name TEXT,
    active TINYINT(1) NOT NULL,
    visits INT UNSIGNED NOT NULL,
    score DECIMAL(10, 2) NOT NULL,
    created_at DATETIME NOT NULL,
    born YEAR,
    kind ENUM('admin', 'member') NOT NULL,
    flags BIT(8) NOT NULL,
    doc JSON NOT NULL
);
