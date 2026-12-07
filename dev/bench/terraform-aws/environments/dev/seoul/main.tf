module "network" {
  source     = "../../../modules/regional-network"
  name       = "podbag-mirror-dev-seoul"
  cidr_block = "10.10.0.0/16"
}
