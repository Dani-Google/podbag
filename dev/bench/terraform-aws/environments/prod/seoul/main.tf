module "network" {
  source     = "../../../modules/regional-network"
  name       = "podbag-mirror-prod-seoul"
  cidr_block = "10.20.0.0/16"
}
